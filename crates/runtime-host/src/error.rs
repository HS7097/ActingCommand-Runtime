// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::{ContractLocation, DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::outcome::{CauseRelation, Code, Location, Outcome, VocabularyToken};
use actingcommand_contract::{
    CleanupCauseDraft, DiagnosticDetailDraft, InstanceId, ResourceQuiescence, RuntimeErrorCode,
    RuntimeErrorProjection,
};
use actingcommand_execution_kernel::{
    ExecutionFailureContext, ExecutionKernelCode, ExecutionKernelError,
};
use actingcommand_runtime_state::RuntimeStateError;
use actingcommand_scheduler::SchedulerError;
use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub type RuntimeHostResult<T> = Result<T, RuntimeHostError>;

/// The fixed B7 failure joins. Each join retains both original errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuntimeFailureRelation {
    AdmissionRecord,
    DiagnosticArchive,
    LifecycleRecord,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RuntimeCompleteFailure {
    pub(crate) primary: RuntimeHostError,
    pub(crate) secondary: Vec<(RuntimeFailureRelation, RuntimeHostError)>,
}

/// Original values held only while returning a B7 archive/recording failure.
#[derive(Clone, PartialEq, serde::Serialize)]
pub(crate) enum PpocrFailureSource {
    Pages(Box<actingcommand_page_detector::PageBatchResult>),
    Recognition(Box<actingcommand_recognition_pack::RecognitionPackError>),
    Observation {
        status: actingcommand_contract::PageObservationStatus,
        facts: actingcommand_contract::ObservationFacts,
    },
    Saved {
        message: String,
        conflicting_pages: Option<Vec<String>>,
    },
}

#[derive(Clone)]
pub struct RuntimeHostError {
    code: HostErrorCode,
    operation: HostErrorOperation,
    projection: Box<RuntimeErrorProjection>,
    /// ISO-M (#419): what the error's constructor said about its scope ([`Self::scope_at`]).
    scope: ScopeTag,
    pub(crate) lifecycle: Box<RuntimeHostFailureContext>,
}

/// ISO-M (#419, R0.1): what one failure concerns, and so how much work it may stop. One
/// emulator's fault must not stop the whole Runtime: only a `Global` failure latches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureScope {
    /// The Runtime as a whole cannot run normally: the failure latches the Runtime.
    Global,
    /// The failure originates in, or concerns only, this instance: it holds the instance (a
    /// resource fence), and every other instance goes on dispatching and executing.
    Instance(InstanceId),
    /// The failure concerns one request or operation, and its instance is sound: only the
    /// operation fails, with its own code.
    Operation,
}

/// ISO-M (#419, §6): the scope a failure's constructor gave it. `into_fatal`, the poisons,
/// `with_caused_by` and the other wrappers keep it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeTag {
    /// No constructor said: the failure takes its scope from its projection, `Global` when it
    /// is fatal (fail-safe) and `Operation` otherwise.
    Untagged,
    /// The failure concerns one instance only: the instance it names, else the instance of the
    /// boundary that contains it ([`RuntimeHostError::instance_scoped`]).
    Instance,
}

/// The code a [`RuntimeHostError`] carries: a registered code, or the spelling of a code that
/// it relays from an error type whose owner has not typed its codes yet (Workflow #378 A2b).
#[derive(Clone, Copy)]
enum HostErrorCode {
    Registered(Code),
    /// A code of the store, state, execution or policy crates (or of another error that relays
    /// one), carried as its spelling until A2c and A2d type those crates' codes.
    Relayed {
        relayed_code: &'static str,
    },
}

impl HostErrorCode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Registered(code) => code.as_str(),
            Self::Relayed { relayed_code } => relayed_code,
        }
    }
}

/// The operation a [`RuntimeHostError`] names: a registered location, or the spelling of an
/// operation that it relays together with a relayed code (Workflow #378 A2b).
#[derive(Clone, Copy)]
enum HostErrorOperation {
    Registered(Location),
    /// An operation of the store, state, execution or policy crates, carried as its spelling
    /// until A2c and A2d type those crates' locations.
    Relayed {
        relayed_operation: &'static str,
    },
}

impl HostErrorOperation {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Registered(operation) => operation.as_str(),
            Self::Relayed { relayed_operation } => relayed_operation,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct RuntimeHostFailureContext {
    pub(crate) installation_effect: Option<actingcommand_contract::EffectDisposition>,
    diagnostics: ExecutionFailureContext,
    /// The registered lifecycle stage the failure arose in (ledger revision 3: the `stage` of
    /// its runtime lifecycle failure's outcome).
    pub(crate) failure_stage: Option<Location>,
    pub(crate) ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    pub(crate) ppocr_message: Option<String>,
    pub(crate) ppocr_source: Option<Arc<PpocrFailureSource>>,
    pub(crate) ppocr_artifact_failure:
        Option<Arc<actingcommand_artifact_store::ArtifactStoreError>>,
    pub(crate) complete_failure: Option<Box<RuntimeCompleteFailure>>,
    pub(crate) task_timing: Option<Box<actingcommand_contract::TaskTimingObservations>>,
    pub(crate) capacity: Option<actingcommand_contract::CapacityDecision>,
    pub(crate) raw_os_error: Option<i32>,
    pub(crate) incomplete_device_diagnostic_summary: Option<(&'static str, &'static str)>,
    /// Slice #315-B2c-2: the previous owner probe behind an `owner_resource_unconfirmed`
    /// refusal (`pid <n> alive` or `probe unknown: <reason>`), shown after the code.
    pub(crate) owner_probe: Option<String>,
    /// Workflow #381 A R3′: the `(code, operation)` of the condition latched in the Runtime's
    /// fatal state that stopped an install start; shown after the operation as
    /// `cause=<code> cause_operation=<operation>` on the developer line and in the transition's
    /// status fact. The ledger records it as the `caused_by` link of the error's outcome.
    pub(crate) latched_cause: Option<(&'static str, &'static str)>,
    /// The failure behind this error (ledger revision 3): the `caused_by` link of its outcome.
    pub(crate) caused_by: Option<Outcome>,
    /// Workflow #378 A6a: facts measured before the failure, the `note` links of its outcome
    /// (a failed ledger open's `ledger_open_measured`, model section 7.4 N1).
    notes: Vec<Outcome>,
    /// The error's outcome with the values its code declares, when its producer attached them
    /// ([`RuntimeHostError::with_outcome_values`]); otherwise the outcome is its code and
    /// operation alone.
    outcome_values: Option<Outcome>,
    pub(crate) instance_id: Option<InstanceId>,
    pub(crate) resource_quiescence: Option<ResourceQuiescence>,
    pub(crate) policy_rejection: Option<Box<actingcommand_contract::PolicyDispatchRejection>>,
    pub(crate) resource_declaration:
        Option<Box<actingcommand_contract::ResourceDeclarationRejection>>,
    pub(crate) resource_declaration_event: Option<actingcommand_contract::TerminalEvent>,
    /// The field-positioned rejection of an `ApplyResourceTargets` document (Workflow #308
    /// RT-S1a); its receipt carries it and nothing is recorded.
    pub(crate) resource_targets_rejection:
        Option<Box<actingcommand_contract::ResourceTargetsRejection>>,
    /// RUN-SCOPE (0.12.149): the failure is a breach of one run's own account
    /// ([`RuntimeHostError::into_run_breach`]). In memory only; no record carries it.
    run_breach: bool,
    /// Since 0.12.197: the failure is of a run's display map or task geometry, not of its device
    /// ([`RuntimeHostError::into_display_failure`]). In memory only; no record carries it.
    display_failure: bool,
    /// Since 0.12.198: the failure is the run's own verdict, not one of its device
    /// ([`RuntimeHostError::into_run_verdict`]). In memory only; no record carries it.
    run_verdict: bool,
}

impl PartialEq for RuntimeHostError {
    fn eq(&self, other: &Self) -> bool {
        self.code() == other.code()
            && self.operation() == other.operation()
            && self.projection == other.projection
            && self.scope == other.scope
            && self.lifecycle.complete_failure == other.lifecycle.complete_failure
            && self.lifecycle.failure_stage == other.lifecycle.failure_stage
            && self.lifecycle.installation_effect == other.lifecycle.installation_effect
            && self.lifecycle.ppocr_message == other.lifecycle.ppocr_message
            && self.lifecycle.ppocr_source == other.lifecycle.ppocr_source
            && self.lifecycle.ppocr_diagnostics == other.lifecycle.ppocr_diagnostics
            && self.lifecycle.ppocr_artifact_failure == other.lifecycle.ppocr_artifact_failure
            && self.diagnostic_detail() == other.diagnostic_detail()
            && self.cleanup_cause() == other.cleanup_cause()
            && self.lifecycle.policy_rejection == other.lifecycle.policy_rejection
            && self.lifecycle.resource_declaration == other.lifecycle.resource_declaration
            && self.lifecycle.resource_declaration_event
                == other.lifecycle.resource_declaration_event
            && self.lifecycle.resource_targets_rejection
                == other.lifecycle.resource_targets_rejection
            && self.lifecycle.incomplete_device_diagnostic_summary
                == other.lifecycle.incomplete_device_diagnostic_summary
            && self.lifecycle.owner_probe == other.lifecycle.owner_probe
            && self.lifecycle.latched_cause == other.lifecycle.latched_cause
            && self.lifecycle.caused_by == other.lifecycle.caused_by
            && self.lifecycle.notes == other.lifecycle.notes
            && self.lifecycle.outcome_values == other.lifecycle.outcome_values
    }
}
impl Eq for RuntimeHostError {}

impl From<actingcommand_policy::PolicyEvaluationError> for RuntimeHostError {
    fn from(error: actingcommand_policy::PolicyEvaluationError) -> Self {
        // Workflow #355 D12: the lifecycle record names the policy's failure. Ledger revision 3
        // keeps its code as the `caused_by` link. ISO-PE (#419): the link carries the refused
        // input's values when the check named it (`policy_input`, `policy_input_problem`, the
        // fact key, instance, task or pool, and a time check's two times), and the policy's code
        // and developer text are the native detail (`contracts/scheduling/README.md`), so a
        // record of the rejection says which input was refused and why.
        let mut result = Self::request(
            HostCode::PolicyEvaluationRejected,
            HostLocation::EvaluatePolicyCycle,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_native_detail(error.to_string());
        result.lifecycle.caused_by = Some(error.outcome());
        result
    }
}

impl RuntimeHostError {
    pub(crate) fn diagnostics(&self) -> &ExecutionFailureContext {
        &self.lifecycle.diagnostics
    }

    pub(crate) fn with_native_failure_detail(
        mut self,
        detail: actingcommand_contract::LifecycleNativeDetail,
    ) -> Self {
        self.lifecycle.diagnostics = self.lifecycle.diagnostics.with_native_detail(detail);
        self
    }

    pub(crate) fn with_recording_from(mut self, source: &Self) -> Self {
        self.lifecycle.diagnostics = self
            .lifecycle
            .diagnostics
            .with_recording_from(source.diagnostics());
        self
    }

    pub(crate) fn with_related_causes(mut self, related: &Self) -> Self {
        self.lifecycle.diagnostics = self
            .lifecycle
            .diagnostics
            .with_related_causes(related.diagnostics());
        self
    }

    pub(crate) fn with_failure_stage(mut self, stage: impl Into<Location>) -> Self {
        let stage: Location = stage.into();
        self.lifecycle.failure_stage.get_or_insert(stage);
        if let Some(complete) = &mut self.lifecycle.complete_failure {
            complete
                .primary
                .lifecycle
                .failure_stage
                .get_or_insert(stage);
        }
        self
    }

    pub(crate) fn has_ppocr_diagnostics(&self) -> bool {
        !self.lifecycle.ppocr_diagnostics.is_empty()
            || self
                .lifecycle
                .complete_failure
                .as_ref()
                .is_some_and(|complete| {
                    complete.primary.has_ppocr_diagnostics()
                        || complete
                            .secondary
                            .iter()
                            .any(|(_, error)| error.has_ppocr_diagnostics())
                })
    }

    /// Joins one of B7's original admission/archive/recording boundaries. Callers
    /// join once per boundary; this is not a retry or an input-driven error queue.
    pub(crate) fn with_complete_failure(
        mut self,
        relation: RuntimeFailureRelation,
        mut secondary: Self,
    ) -> Self {
        let mut projection = self.projection.clone();
        projection.fatal |= secondary.is_fatal();
        if secondary.projection.code == RuntimeErrorCode::LedgerFailure {
            projection = secondary.projection.clone();
        }
        let mut complete = self
            .lifecycle
            .complete_failure
            .take()
            .map(|value| *value)
            .unwrap_or_else(|| RuntimeCompleteFailure {
                primary: self.clone(),
                secondary: Vec::new(),
            });
        match secondary.lifecycle.complete_failure.take() {
            Some(other) => {
                complete.secondary.push((relation, other.primary));
                complete.secondary.extend(other.secondary);
            }
            None => complete.secondary.push((relation, secondary)),
        }
        let mut combined = self;
        combined.projection = projection;
        combined.lifecycle.complete_failure = Some(Box::new(complete));
        combined
    }

    /// Complete original public displays for the process shell. Native details
    /// remain in the original typed errors and the Ledger's privacy projection.
    pub fn complete_message(&self) -> String {
        if let Some(complete) = &self.lifecycle.complete_failure {
            let mut message = complete.primary.complete_message();
            for (relation, error) in &complete.secondary {
                message.push_str(&format!("; {relation:?}: {}", error.complete_message()));
            }
            return message;
        }
        match self.lifecycle.failure_stage {
            Some(stage) => format!("{self} [stage={stage}]"),
            None => self.to_string(),
        }
    }

    /// The policy dispatch rejection of this error: the one recorded on it, else one of its
    /// outcome (ledger revision 3: the refusal's code with its `operation`; no `fatal` flag).
    pub(crate) fn policy_rejection(&self) -> actingcommand_contract::PolicyDispatchRejection {
        self.lifecycle
            .policy_rejection
            .as_deref()
            .cloned()
            .unwrap_or_else(|| actingcommand_contract::PolicyDispatchRejection {
                outcome: self.outcome(),
                budget: None,
                next_eligible_unix_ms: None,
            })
    }

    /// The error as an outcome (ledger revision 3): its code (a registered one, or the spelling
    /// it relays, whose category the embedded catalog gives) with its `operation` (a registered
    /// location, or the relayed spelling when the catalog lists it), and the failure behind it
    /// as its `caused_by` link. Every record that carries this failure builds its outcome here.
    pub(crate) fn outcome(&self) -> Outcome {
        let outcome = self
            .lifecycle
            .outcome_values
            .clone()
            .unwrap_or_else(|| self.code_outcome());
        let outcome = match &self.lifecycle.caused_by {
            Some(cause) => outcome.caused_by(cause.clone()),
            None => outcome,
        };
        self.lifecycle
            .notes
            .iter()
            .cloned()
            .fold(outcome, |outcome, note| {
                outcome.link(CauseRelation::Note, note)
            })
    }

    /// This error with a fact measured before it failed as a `note` link of its outcome
    /// (Workflow #378 A6a).
    pub(crate) fn with_note(mut self, note: Outcome) -> Self {
        self.lifecycle.notes.push(note);
        self
    }

    /// The outcome a record of this failure carries as its own (`capture.failed`,
    /// `input.failed`, a `runtime.failed` of the error; ledger revision 3): [`Self::outcome`]
    /// with the error's native text as a `caused_by` foreign link, `foreign_os_error` when the
    /// error has an OS error number. A lifecycle failure takes [`Self::outcome`] instead: its
    /// draft attaches the native text and the OS error itself.
    pub(crate) fn record_outcome(&self) -> Outcome {
        let outcome = self.outcome();
        let native = self.diagnostics().native_detail();
        match (native, self.lifecycle.raw_os_error) {
            (Some(native), Some(os_error)) => outcome.caused_by(native.os_outcome(os_error)),
            (Some(native), None) => outcome.caused_by(native.outcome()),
            (None, Some(os_error)) => {
                outcome.caused_by(actingcommand_contract::os_error_outcome(os_error))
            }
            (None, None) => outcome,
        }
    }

    /// The outcome of the error's code with its operation, before any value or link.
    fn code_outcome(&self) -> Outcome {
        let outcome = match self.code {
            HostErrorCode::Registered(code) => Outcome::new(code),
            HostErrorCode::Relayed { relayed_code } => Outcome::relayed(relayed_code),
        };
        let operation = match self.operation {
            HostErrorOperation::Registered(operation) => Some(operation),
            HostErrorOperation::Relayed { relayed_operation } => {
                Location::relayed(relayed_operation)
            }
        };
        match operation {
            Some(operation) => outcome.operation(operation),
            None => outcome,
        }
    }

    /// This error with the values its code declares on its outcome (ledger revision 3): `values`
    /// receives the outcome of the error's code and operation and returns it with the values. Values
    /// attached before are replaced, not kept: [`Self::with_more_outcome_values`] adds to them.
    pub(crate) fn with_outcome_values(mut self, values: impl FnOnce(Outcome) -> Outcome) -> Self {
        let outcome = values(self.code_outcome());
        self.lifecycle.outcome_values = Some(outcome);
        self
    }

    /// #503 EMU-UNSTOP: `values` added to the values its producer attached
    /// ([`Self::with_outcome_values`]), or to its code's own outcome when it attached none.
    pub(crate) fn with_more_outcome_values(
        mut self,
        values: impl FnOnce(Outcome) -> Outcome,
    ) -> Self {
        let outcome = match self.lifecycle.outcome_values.take() {
            Some(outcome) => outcome,
            None => self.code_outcome(),
        };
        self.lifecycle.outcome_values = Some(values(outcome));
        self
    }

    /// Whether the error's producer attached values to its outcome
    /// ([`Self::with_outcome_values`]): the outcome is then more than its code and operation, and
    /// a record that carries only those does not carry the failure (ledger revision 3).
    pub(crate) fn has_outcome_values(&self) -> bool {
        self.lifecycle.outcome_values.is_some()
    }

    pub(crate) fn artifact(error: actingcommand_artifact_store::ArtifactStoreError) -> Self {
        let fatal = error.is_fatal();
        Self::artifact_as(error, fatal)
    }

    /// Workflow #375 R5b: an artifact-store failure of a material read, which leaves the
    /// Runtime running: a request error with the store's code, operation and native detail,
    /// whatever the store's own category.
    pub(crate) fn artifact_read(error: actingcommand_artifact_store::ArtifactStoreError) -> Self {
        Self::artifact_as(error, false)
    }

    fn artifact_as(error: actingcommand_artifact_store::ArtifactStoreError, fatal: bool) -> Self {
        let mut result = if fatal {
            Self::relayed_fatal(
                error.code(),
                error.operation(),
                RuntimeErrorCode::RuntimeHalted,
            )
        } else {
            Self::relayed_request(
                error.code(),
                error.operation(),
                RuntimeErrorCode::InvalidRequest,
            )
        };
        result = result.with_native_failure_detail(error.native_detail());
        // #411 A36b: a failed seal names the byte counts it compared. #503 SEAL-KEEP: and the
        // staged file's digest, by which the file the store kept is found.
        if let Some(compared) = error.compared_bytes() {
            result = result.with_outcome_values(|outcome| {
                outcome
                    .expected_bytes(compared.written_bytes)
                    .actual_bytes(compared.staged_bytes)
                    .actual_sha256(compared.staged_sha256)
            });
        }
        result.lifecycle.capacity = error.capacity().cloned();
        result.lifecycle.raw_os_error = error.raw_os_error();
        result
    }
    /// The code's spelling: a registered code, or one the error relays (A2c and A2d type the
    /// relayed ones, then this returns a [`Code`]).
    pub const fn code(&self) -> &'static str {
        self.code.as_str()
    }

    /// The operation's spelling: a registered location, or one the error relays (A2c and A2d
    /// type the relayed ones, then this returns a [`Location`]).
    pub const fn operation(&self) -> &'static str {
        self.operation.as_str()
    }

    pub const fn is_fatal(&self) -> bool {
        self.projection.fatal
    }

    pub fn projection(&self) -> &RuntimeErrorProjection {
        &self.projection
    }

    /// ISO-M (#419, R0.1-R0.4): the scope of this failure.
    /// - A failure joined with a `Global` one (B7) is `Global`.
    /// - An untagged failure is `Global` when it is fatal (fail-safe: the Global list names
    ///   it, or no slice has classified its path yet) and `Operation` otherwise.
    /// - An instance-scoped failure ([`Self::instance_scoped`]) is `Instance` of the instance it
    ///   names, else of `boundary_instance`; it stays `Global` when its code is on the closed
    ///   Global list, and when neither names an instance.
    pub(crate) fn scope_at(&self, boundary_instance: Option<InstanceId>) -> FailureScope {
        let joined_global = self
            .lifecycle
            .complete_failure
            .as_ref()
            .is_some_and(|complete| {
                complete
                    .secondary
                    .iter()
                    .any(|(_, error)| error.scope_at(None) == FailureScope::Global)
            });
        if joined_global {
            return FailureScope::Global;
        }
        match self.scope {
            ScopeTag::Untagged if self.projection.fatal => FailureScope::Global,
            ScopeTag::Untagged => FailureScope::Operation,
            ScopeTag::Instance if crate::host::failure_scope::is_global_code(self.code()) => {
                FailureScope::Global
            }
            ScopeTag::Instance => self
                .lifecycle
                .instance_id
                .or(boundary_instance)
                .map_or(FailureScope::Global, FailureScope::Instance),
        }
    }

    /// ISO-M (#419): the scope of this failure without a boundary's instance
    /// ([`Self::scope_at`]).
    pub fn scope(&self) -> FailureScope {
        self.scope_at(None)
    }

    /// ISO-M (#419, R0.2, §6): whether this failure may stop the Runtime: latch it, end
    /// actingd's driver or monitor, end a shared thread, fail a start or block the watchdog.
    /// Only a `Global` failure may; `is_fatal` says only how severe the failure is for the work
    /// that met it.
    pub fn halts_runtime(&self) -> bool {
        self.scope() == FailureScope::Global
    }

    /// ISO-M (#419, §6): this failure concerns only one instance: the instance it names, else
    /// the instance of the boundary that contains it ([`Self::scope_at`]). Its boundary fences
    /// that instance instead of latching the Runtime (`contain_failure`); a code of the Global
    /// list stays `Global`.
    pub(crate) fn instance_scoped(mut self) -> Self {
        self.scope = ScopeTag::Instance;
        self
    }

    /// ISO-M (#419, §6, R0.6): a failure that originates in `instance` and leaves that
    /// instance's state unknown (its device, session, backend, lease or key, worker, a lock of
    /// its own, an invariant about its data). It is severe for the work that met it (a fatal
    /// projection with `runtime_code`), and its boundary fences `instance` instead of latching
    /// the Runtime.
    pub(crate) fn instance_fault(
        code: impl Into<Code>,
        operation: impl Into<Location>,
        runtime_code: RuntimeErrorCode,
        instance: InstanceId,
    ) -> Self {
        let mut error = Self::with_projection(
            code,
            operation,
            RuntimeErrorProjection::new(runtime_code, true),
        )
        .instance_scoped();
        error.lifecycle.instance_id = Some(instance);
        error
    }

    /// This error as the outcome of a denied or failed receipt (Workflow #378 A4, model section
    /// 7.2): the outcome its ledger record carries ([`Self::outcome`]: its code on top with the
    /// values its producer attached, its operation, and the failure behind it as the `caused_by`
    /// link), with its projection's Runtime error code, halt, holder and retry as values
    /// ([`RuntimeErrorProjection::with_receipt_values`]). A receipt and the record of the same
    /// failure carry one outcome; a relayed spelling the catalog does not list tops both as
    /// `outcome_relay_unregistered` with its `raw_code`.
    pub(crate) fn receipt_outcome(&self) -> Outcome {
        self.projection.with_receipt_values(self.outcome())
    }

    /// ISO-M (#419; #411 A54): [`Self::receipt_outcome`] whose `host_halted` is `true` only when
    /// the Runtime latched (`runtime_latched`, its fatal state when the receipt is written). How
    /// severe the failure was for its own work does not make the receipt say the host halted;
    /// on a host that latched, the receipt is [`Self::receipt_outcome`] unchanged.
    pub(crate) fn receipt_outcome_latched(&self, runtime_latched: bool) -> Outcome {
        let mut projection = self.projection.as_ref().clone();
        projection.fatal &= runtime_latched;
        projection.with_receipt_values(self.outcome())
    }

    /// Workflow #378 A6a (model section 2.3, M1a): how a latched host answers a later request.
    /// A fatal condition answers as itself, so the fatal-link rule holds; an error condition
    /// answers as `runtime_halted`, with the condition as its `caused_by` link and the
    /// condition's projection (its Runtime error code and the halt) kept.
    pub(crate) fn latched_answer(self) -> Self {
        let condition = self.outcome();
        if condition.holds_fatal() {
            return self;
        }
        Self::with_projection(
            RuntimeErrorCode::RuntimeHalted,
            HostLocation::ReadRuntimeFatal,
            self.projection.as_ref().clone(),
        )
        .with_caused_by(condition)
    }

    /// Workflow #378 A6a (model section 7.4): the error as actingd's daemon line and terminal
    /// outcome carry it. It is the outcome its record carries ([`Self::record_outcome`]: the
    /// code, its values and operation, the failure behind it and the native text as a foreign
    /// link), with the stage it arose in and each joined original error (B7) as a link of its
    /// relation. A joined error with a fatal outcome under a top that is not fatal tops the
    /// outcome instead, so a fatal link always sits under a fatal top.
    pub fn daemon_outcome(&self) -> Outcome {
        let Some(complete) = &self.lifecycle.complete_failure else {
            return self.staged_record_outcome();
        };
        complete.secondary.iter().fold(
            complete.primary.staged_record_outcome(),
            |top, (relation, error)| {
                let relation = match relation {
                    RuntimeFailureRelation::AdmissionRecord => CauseRelation::AdmissionRecord,
                    RuntimeFailureRelation::DiagnosticArchive => CauseRelation::DiagnosticArchive,
                    RuntimeFailureRelation::LifecycleRecord => CauseRelation::LifecycleRecord,
                };
                top.joined(relation, error.staged_record_outcome())
            },
        )
    }

    /// [`Self::record_outcome`] with the lifecycle stage the failure arose in.
    fn staged_record_outcome(&self) -> Outcome {
        let outcome = self.record_outcome();
        match self.lifecycle.failure_stage {
            Some(stage) if outcome.value("stage").is_none() => outcome.stage(stage),
            _ => outcome,
        }
    }

    /// This refusal naming the lease it refused (Workflow #378 A4): `lease_expired` and
    /// `lease_missing` carry it as `lease_id` wherever the token is in scope. An error with any
    /// other code is returned as it is.
    pub(crate) fn naming_lease(self, lease_id: actingcommand_contract::LeaseId) -> Self {
        if !spelled(
            self.code(),
            &[
                RuntimeErrorCode::LeaseExpired.code(),
                RuntimeErrorCode::LeaseMissing.code(),
            ],
        ) {
            return self;
        }
        let lease_id = crate::failure_identity::identifier_text(&lease_id);
        self.with_outcome_values(|outcome| outcome.lease_id(lease_id))
    }

    pub fn resource_declaration(
        &self,
    ) -> Option<&actingcommand_contract::ResourceDeclarationRejection> {
        self.lifecycle.resource_declaration.as_deref()
    }

    pub fn resource_targets_rejection(
        &self,
    ) -> Option<&actingcommand_contract::ResourceTargetsRejection> {
        self.lifecycle.resource_targets_rejection.as_deref()
    }

    /// The bounded native detail, if any. The ledger keeps it under its declared sensitivity;
    /// a process shell prints it only for refusals whose detail it knows to carry no device or
    /// vendor output, such as the catalog plan's remedy (Workflow #361 A).
    pub fn native_detail(&self) -> Option<&str> {
        self.diagnostics()
            .native_detail()
            .map(actingcommand_contract::LifecycleNativeDetail::text)
    }

    /// A refused `ApplyResourceTargets` document: non-fatal `InvalidRequest`, host code
    /// `resource_targets_rejected`, carrying the field-positioned rejection.
    pub(crate) fn resource_targets_rejected(
        rejection: actingcommand_contract::ResourceTargetsRejection,
    ) -> Self {
        let mut error = Self::request(
            HostCode::ResourceTargetsRejected,
            ContractLocation::ApplyResourceTargets,
            RuntimeErrorCode::InvalidRequest,
        );
        error.lifecycle.resource_targets_rejection = Some(Box::new(rejection));
        error
    }

    pub(crate) fn into_fatal(mut self) -> Self {
        self.projection.fatal = true;
        self
    }

    /// Workflow #513 B1-3a (the coordinator's ruling 80): fatal, and `Global` whatever its
    /// constructor said of its scope: a failure after an instance removal's door stops the
    /// Runtime even when it names the removed instance, which no boundary may fence instead
    /// ([`Self::scope_at`]: an untagged fatal failure is `Global`). Its code, operation, causes
    /// and the instance it names stay.
    pub(crate) fn into_global_fatal(mut self) -> Self {
        self.projection.fatal = true;
        self.scope = ScopeTag::Untagged;
        self
    }

    /// RUN-SCOPE (0.12.149; `contracts/runtime-outcomes.md`, "A breach of one run's own
    /// account"): this request error as a breach of one run's own account: a check of what the
    /// run's kernel sent the host (the order, pairing, identity, count or size of its records)
    /// or of the host's own state of that run failed. Only that run ends, with this error's code;
    /// the run's requests tell it ([`Self::is_run_breach`]) and answer it again until the run
    /// ends. Its code, operation, values and scope stay.
    pub(crate) fn into_run_breach(mut self) -> Self {
        self.lifecycle.run_breach = true;
        self
    }

    /// RUN-SCOPE: whether this error is a breach of one run's own account
    /// ([`Self::into_run_breach`]) that is not fatal.
    pub(crate) fn is_run_breach(&self) -> bool {
        self.lifecycle.run_breach && !self.projection.fatal
    }

    /// Since 0.12.197 (`contracts/runtime-config.md`, "The `device_link` section"): this request
    /// error as a failure of a run's display map or task geometry: a frame the device delivered
    /// could not be mapped, measured or calibrated, an input could not be mapped to it, or the
    /// run's own account of its geometry did not hold. The device did what it was asked, so a lost
    /// device link is not why (`HostShared::device_link_lost`), although the projection is that of
    /// a failed capture or backend operation. A read of the device's geometry that failed is the
    /// device's and is not marked. Its code, operation, values, projection and scope stay.
    pub(crate) fn into_display_failure(mut self) -> Self {
        self.lifecycle.display_failure = true;
        self
    }

    /// Whether this error is a failure of a run's display map or task geometry, not of its device
    /// ([`Self::into_display_failure`]).
    pub(crate) fn is_display_failure(&self) -> bool {
        self.lifecycle.display_failure
    }

    /// Since 0.12.198 (`contracts/runtime-config.md`, "The `device_link` section"): this request
    /// error as a verdict of the run itself: its navigation, its handling of a page or a dialog it
    /// met, or a wait of its own ended it, on what the device had shown. A lost device link is not
    /// why (`HostShared::device_link_lost`), although the projection is that of a failed backend
    /// operation or capture. A device failure met on the way there is its own error and is not
    /// marked. Its code, operation, values, projection and scope stay.
    pub(crate) fn into_run_verdict(mut self) -> Self {
        self.lifecycle.run_verdict = true;
        self
    }

    /// Whether this error is the run's own verdict, not a failure of its device
    /// ([`Self::into_run_verdict`]).
    pub(crate) fn is_run_verdict(&self) -> bool {
        self.lifecycle.run_verdict
    }

    pub(crate) fn diagnostic_detail(&self) -> Option<&DiagnosticDetailDraft> {
        self.diagnostics().diagnostic_detail()
    }

    pub(crate) fn with_diagnostic_detail(mut self, detail: DiagnosticDetailDraft) -> Self {
        self.lifecycle.diagnostics = self.lifecycle.diagnostics.with_diagnostic_detail(detail);
        self
    }

    pub(crate) fn cleanup_cause(&self) -> Option<&CleanupCauseDraft> {
        self.diagnostics().cleanup_cause()
    }

    pub(crate) fn fatal(
        code: impl Into<Code>,
        operation: impl Into<Location>,
        runtime_code: RuntimeErrorCode,
    ) -> Self {
        Self::with_projection(
            code,
            operation,
            RuntimeErrorProjection::new(runtime_code, true),
        )
    }

    pub(crate) fn request(
        code: impl Into<Code>,
        operation: impl Into<Location>,
        runtime_code: RuntimeErrorCode,
    ) -> Self {
        Self::with_projection(
            code,
            operation,
            RuntimeErrorProjection::new(runtime_code, false),
        )
    }

    pub(crate) fn with_projection(
        code: impl Into<Code>,
        operation: impl Into<Location>,
        projection: RuntimeErrorProjection,
    ) -> Self {
        Self::build(
            HostErrorCode::Registered(code.into()),
            HostErrorOperation::Registered(operation.into()),
            projection,
        )
    }

    /// A fatal error that relays the code and operation of another owner's error as spellings
    /// (the store, state, execution and policy crates; A2c and A2d type them and remove it).
    pub(crate) fn relayed_fatal(
        relayed_code: &'static str,
        relayed_operation: &'static str,
        runtime_code: RuntimeErrorCode,
    ) -> Self {
        Self::relayed_with_projection(
            relayed_code,
            relayed_operation,
            RuntimeErrorProjection::new(runtime_code, true),
        )
    }

    /// A request error that relays the code and operation of another owner's error as spellings
    /// (the store, state, execution and policy crates; A2c and A2d type them and remove it).
    pub(crate) fn relayed_request(
        relayed_code: &'static str,
        relayed_operation: &'static str,
        runtime_code: RuntimeErrorCode,
    ) -> Self {
        Self::relayed_with_projection(
            relayed_code,
            relayed_operation,
            RuntimeErrorProjection::new(runtime_code, false),
        )
    }

    /// An error with the given projection that relays the code and operation of another owner's
    /// error as spellings (A2c and A2d type them and remove this bridge).
    pub(crate) fn relayed_with_projection(
        relayed_code: &'static str,
        relayed_operation: &'static str,
        projection: RuntimeErrorProjection,
    ) -> Self {
        Self::build(
            HostErrorCode::Relayed { relayed_code },
            HostErrorOperation::Relayed { relayed_operation },
            projection,
        )
    }

    fn build(
        code: HostErrorCode,
        operation: HostErrorOperation,
        projection: RuntimeErrorProjection,
    ) -> Self {
        Self {
            code,
            operation,
            projection: Box::new(projection),
            scope: ScopeTag::Untagged,
            lifecycle: Box::default(),
        }
    }

    pub(crate) fn scheduler(operation: impl Into<Location>, error: &SchedulerError) -> Self {
        Self::with_projection(error.code(), operation, error.projection())
    }

    /// A failure of the execution kernel: its device, session or backend failure keeps the
    /// kernel's code and severity, and (ISO-2, #419 R1) concerns only the session's instance,
    /// the instance it names, else the instance of the boundary that contains it: the boundary
    /// fences that instance (or the run fails), and the Runtime does not latch. A kernel code on
    /// the closed Global list (the session registry, an OS thread) stays `Global`.
    pub(crate) fn execution(operation: impl Into<Location>, error: &ExecutionKernelError) -> Self {
        let kernel_code = error.code().as_str();
        let runtime_code = match kernel_code {
            _ if spelled(kernel_code, &[SharedCode::FrameWorkspaceUnavailable.code()]) => {
                RuntimeErrorCode::InvalidRequest
            }
            _ if spelled(
                kernel_code,
                &[DeviceSelfCheckFailure::InputBackendOpenFailed.code()],
            ) =>
            {
                RuntimeErrorCode::BackendOpenFailed
            }
            _ if spelled(
                kernel_code,
                &[SharedCode::InputBackendOperationFailed.code()],
            ) =>
            {
                RuntimeErrorCode::BackendOperationFailed
            }
            _ if spelled(
                kernel_code,
                &[
                    DeviceSelfCheckFailure::CaptureBackendOpenFailed.code(),
                    SharedCode::CaptureFrameInvalid.code(),
                    SharedCode::CaptureBackendOperationFailed.code(),
                    ExecutionKernelCode::ExecutionSessionClosePending.code(),
                    ExecutionKernelCode::CaptureGeometryKernelBusy.code(),
                    ExecutionKernelCode::CaptureGeometryKernelClosed.code(),
                    ExecutionKernelCode::CaptureGeometrySessionMissing.code(),
                    ExecutionKernelCode::CaptureGeometrySessionChanged.code(),
                    ExecutionKernelCode::CaptureGeometryQueueFull.code(),
                    ExecutionKernelCode::CaptureGeometryDeadlineElapsed.code(),
                    ExecutionKernelCode::CaptureGeometrySessionBusy.code(),
                    ExecutionKernelCode::CaptureGeometrySessionClosed.code(),
                    ExecutionKernelCode::CaptureGeometryReadFailed.code(),
                ],
            ) =>
            {
                RuntimeErrorCode::CaptureFailed
            }
            _ if spelled(
                kernel_code,
                &[ExecutionKernelCode::MonitorObservationUnavailable.code()],
            ) =>
            {
                RuntimeErrorCode::RecognitionFailed
            }
            "monitor_observation_failed" => RuntimeErrorCode::RecognitionFailed,
            _ => RuntimeErrorCode::RuntimeHalted,
        };
        let runtime_error = Self {
            code: HostErrorCode::Registered(error.code()),
            operation: HostErrorOperation::Registered(operation.into()),
            projection: Box::new(RuntimeErrorProjection::new(runtime_code, error.is_fatal())),
            scope: ScopeTag::Instance,
            lifecycle: Box::new(RuntimeHostFailureContext {
                diagnostics: error.failure_context().clone(),
                instance_id: error.instance_id(),
                resource_quiescence: error.resource_quiescence(),
                ..RuntimeHostFailureContext::default()
            }),
        };
        // Workflow #515 ACIPB-WIRE (`contracts/device-binding.md`, "The ACIPB backends"): an
        // Android handset's touch open, input or frame through ACIPB lands on the existing code its
        // cause names, before any value is attached: another writer's seat `device_in_use` (never
        // a code that climbs the ladder), a sleeping phone `device_asleep`, another application in
        // front `application_not_foreground`, a frame no longer the screen `capture_frame_stale`,
        // fix round 1: an input this touch refuses before anything is sent its own code of no
        // ladder class (`acipb_landing_code`); any other cause keeps the operation's own code. Its
        // cause is its value `acipb_problem`.
        let acipb = error.failure_context().acipb_failure().cloned();
        let runtime_error = match &acipb {
            Some(failure) => runtime_error.landed_on(failure),
            None => runtime_error,
        };
        // #411 A50: a failed capture open says why (`capture_open_cause`), with the application
        // package and the emulator instance index when the device backend knows them.
        let runtime_error = if spelled(
            kernel_code,
            &[
                DeviceSelfCheckFailure::CaptureBackendOpenFailed.code(),
                DeviceSelfCheckFailure::PairedBackendOpenFailed.code(),
            ],
        ) {
            let failure = error.failure_context().capture_open_failure();
            runtime_error.with_outcome_values(|outcome| capture_open_values(outcome, failure))
        } else {
            runtime_error
        };
        // #402 HS-3 (register §1.271): a paired open that found no application index names why,
        // `nemu_app_index_missing` with its problem as the failure behind it.
        let runtime_error = match error.failure_context().nemu_app_index_problem() {
            Some(problem)
                if spelled(
                    kernel_code,
                    &[DeviceSelfCheckFailure::PairedBackendOpenFailed.code()],
                ) =>
            {
                runtime_error.with_caused_by(
                    Outcome::new(HostCode::NemuAppIndexMissing)
                        .nemu_app_index_problem(NemuAppIndexProblemToken(problem)),
                )
            }
            _ => runtime_error,
        };
        // Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): an operation the
        // registry refused before anything was opened, because this build has no backend for it
        // on the instance's device system, names that as its cause, whatever operation it was.
        let runtime_error = if error.failure_context().device_system_unsupported() {
            runtime_error.with_caused_by(Outcome::new(HostCode::DeviceSystemBackendMissing))
        } else {
            runtime_error
        };
        // Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): an iOS handset's
        // capture through `acib` that took no frame names its one cause, with `acib`'s own word
        // and stage where it answered them; a picture refused as all black names that.
        let runtime_error = match error.failure_context().ios_capture_failure() {
            Some(failure) => runtime_error.with_caused_by(ios_capture_cause(failure)),
            None => runtime_error,
        };
        let runtime_error = match error.failure_context().frame_refused() {
            Some(actingcommand_device::FrameRefusal::AllBlack) => {
                runtime_error.with_caused_by(Outcome::new(HostCode::CaptureFrameAllBlack))
            }
            None => runtime_error,
        };
        // Workflow #479 IOS-APP (`contracts/device-binding.md`, "An iOS handset", "The application
        // commands"): an iOS handset's application command through `acib` that failed names its
        // one cause, with `acib`'s own word and stage where it answered them.
        let runtime_error = match error.failure_context().ios_application_failure() {
            Some(failure) => runtime_error.with_caused_by(ios_application_cause(failure)),
            None => runtime_error,
        };
        // Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The input"): an
        // iOS handset's input through `acib` that failed names its one cause, with `acib`'s own
        // word where it answered one.
        // Fix round 2: the `acib release` that followed a gesture whose press is not known to have
        // ended, when it failed, is that cause's `cleanup` link, the same code with its own cause.
        let runtime_error = match error.failure_context().ios_input_failure() {
            Some(failure) => {
                let cause = ios_input_cause(failure);
                let cause = match error.failure_context().ios_input_release_failure() {
                    Some(release) => cause.link(CauseRelation::Cleanup, ios_input_cause(release)),
                    None => cause,
                };
                runtime_error.with_caused_by(cause)
            }
            None => runtime_error,
        };
        // Its values go on a code that declares them: one it landed on, or the operation's own
        // code of a touch open, an input, a capture open, a capture or a frame of no usable layout
        // (the two sizes on that last one alone).
        let runtime_error = match acipb {
            Some(failure)
                if acipb_landing_code(&failure).is_some()
                    || spelled(
                        kernel_code,
                        &[
                            DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
                            SharedCode::InputBackendOperationFailed.code(),
                            DeviceSelfCheckFailure::CaptureBackendOpenFailed.code(),
                            SharedCode::CaptureBackendOperationFailed.code(),
                            SharedCode::CaptureFrameInvalid.code(),
                        ],
                    ) =>
            {
                let sizes = spelled(kernel_code, &[SharedCode::CaptureFrameInvalid.code()]);
                runtime_error
                    .with_more_outcome_values(|outcome| acipb_values(outcome, &failure, sizes))
            }
            _ => runtime_error,
        };
        if error.resource_quiescence() == Some(ResourceQuiescence::Unconfirmed) {
            runtime_error.into_fatal()
        } else {
            runtime_error
        }
    }

    /// Workflow #515 ACIPB-WIRE: this error on the existing code `failure`'s cause lands on
    /// (`AcipbProblem::landing`), not fatal; a cause that keeps the operation's own code leaves it
    /// as it is.
    fn landed_on(mut self, failure: &actingcommand_device::AcipbFailure) -> Self {
        let Some(code) = acipb_landing_code(failure) else {
            return self;
        };
        self.code = HostErrorCode::Registered(code);
        self.projection.fatal = false;
        self
    }

    pub(crate) fn readonly_capture(error: &ExecutionKernelError) -> Self {
        let mut result = Self::execution(HostLocation::ExecuteCaptureBackend, error);
        if error.code() == SharedCode::CaptureFrameInvalid.code()
            && error.secondary_code().is_none()
            && error.lifecycle_causes().is_empty()
            && error.cleanup_cause().is_none()
            && error.resource_quiescence() != Some(ResourceQuiescence::Unconfirmed)
        {
            *result.projection =
                RuntimeErrorProjection::new(RuntimeErrorCode::CaptureFailed, false);
        }
        result
    }

    /// A contained task's capture failed on its instance's own capture (#411 A7, Alice
    /// 2026-10-19): the instance's capture backend or paired session would not open, an
    /// operation on an open session failed, or the frame is no usable image, on any capture of
    /// the run. That includes a first capture lost with an unreachable ADB baseline (#316-P4)
    /// and a first capture on a device session kept from an earlier lease that went stale while
    /// adbd answers (Workflow #191 H; the session is closed with the failure and the next
    /// capture opens a new one). Only that run fails: the kernel code stays, projected as a
    /// nonfatal `CaptureFailed`; an unconfirmed close stays fatal.
    pub(crate) fn instance_capture(
        operation: impl Into<Location>,
        error: &ExecutionKernelError,
    ) -> Self {
        let mut result = Self::execution(operation, error);
        if error.resource_quiescence() != Some(ResourceQuiescence::Unconfirmed) {
            *result.projection =
                RuntimeErrorProjection::new(RuntimeErrorCode::CaptureFailed, false);
        }
        result
    }

    /// ISO-2 (#419 R1; ISO-M rows A05, E14, E15, E16): the kernel refused one operation on its
    /// instance's session: a frame commit or resolve met a session that was closed, is closing
    /// or was retired, or a frame that a later capture replaced. Nothing of the instance is
    /// left held, so only that operation fails, with the kernel's code, non-fatal. Its scope is
    /// the session's own instance when the kernel names one, else `instance`'s. An unconfirmed
    /// close and a code on the closed Global list keep the kernel's severity.
    pub(crate) fn instance_operation(
        operation: impl Into<Location>,
        error: &ExecutionKernelError,
        instance: Option<InstanceId>,
    ) -> Self {
        let mut result = Self::execution(operation, error);
        result.lifecycle.instance_id = result.lifecycle.instance_id.or(instance);
        if error.resource_quiescence() != Some(ResourceQuiescence::Unconfirmed)
            && !crate::host::failure_scope::is_global_code(result.code())
        {
            result.projection.fatal = false;
            // ISO-5a (#419; W2-E review, question 4): the Runtime keeps running, so a receipt of
            // this failure no longer says `runtime_halted` (the catch-all of `execution` for a
            // kernel code it does not list): it says `backend_operation_failed`. A code that
            // `execution` maps itself (`capture_failed`, ...) keeps its mapping.
            if result.projection.code == RuntimeErrorCode::RuntimeHalted {
                result.projection.code = RuntimeErrorCode::BackendOperationFailed;
            }
        }
        result
    }

    /// W2-E (#419 R1; ISO-M rows E13, A05): an input whose backend the kernel failed with
    /// `error`, on `instance`'s lease. A refusal that concerns the state of the instance's
    /// session, not its device, fails only the input, as the same refusal at a capture or at a
    /// frame resolve does ([`Self::instance_operation`]): the session was being closed by
    /// another owner (`execution_session_close_in_progress`), its endpoint changed under it
    /// (`execution_instance_identity_mismatch`), or the Nemu input found its frame no longer
    /// committed (`input_frame_not_committed`). Every other kernel failure keeps the kernel's
    /// severity ([`Self::execution`]): a device or backend fault (E02), and a session death until
    /// an input's deaths are counted as a capture's are (ISO-2b). An unconfirmed close and a
    /// code on the closed Global list stay severe either way, and the failure keeps its context,
    /// so a close merged into it is still recorded.
    pub(crate) fn input_backend(
        operation: impl Into<Location>,
        error: &ExecutionKernelError,
        instance: InstanceId,
    ) -> Self {
        if spelled(
            error.code().as_str(),
            &[
                ExecutionKernelCode::ExecutionSessionCloseInProgress.code(),
                ExecutionKernelCode::ExecutionInstanceIdentityMismatch.code(),
                ExecutionKernelCode::InputFrameNotCommitted.code(),
            ],
        ) {
            Self::instance_operation(operation, error, Some(instance))
        } else {
            Self::execution(operation, error)
        }
    }

    pub(crate) fn state(error: &RuntimeStateError) -> Self {
        if error.is_fatal() {
            Self::relayed_fatal(
                error.code(),
                error.operation(),
                RuntimeErrorCode::RuntimeHalted,
            )
        } else {
            Self::relayed_request(
                error.code(),
                error.operation(),
                RuntimeErrorCode::InvalidRequest,
            )
        }
    }

    /// [`Self::with_native_detail`] for MuMuManager's output from a command that exited: the
    /// text becomes a `foreign_mumu_manager_error` link with the exit status as `exit_code`
    /// (ledger revision 3). An exit status is never an OS error.
    pub(crate) fn with_mumu_manager_output(self, output: &str, exit_code: i32) -> Self {
        match actingcommand_contract::LifecycleNativeDetail::bounded(output) {
            Some(native) => {
                self.with_native_failure_detail(native.with_mumu_manager_exit_code(exit_code))
            }
            None => self,
        }
    }

    pub(crate) fn with_native_detail(self, detail: String) -> Self {
        let mut end = detail.len().min(1024);
        while !detail.is_char_boundary(end) {
            end -= 1;
        }
        self.with_native_failure_detail(actingcommand_contract::LifecycleNativeDetail::new(
            &detail[..end],
            end < detail.len(),
        ))
    }

    /// REC-CONTENT (the coordinator's revision of 12-10, W1 and W5): this error without its native
    /// detail. A run that keeps a failure whose record the ledger's content check refused hands it
    /// on so, and a later record of the failure (its lifecycle record, a scheduled run's failure
    /// record, a cleanup joined to it) does not meet the refused text again. Its code, operation,
    /// outcome, scope and recording identity stay.
    pub(crate) fn without_native_detail(mut self) -> Self {
        self.lifecycle.diagnostics = self.lifecycle.diagnostics.without_native_detail();
        self
    }

    /// Workflow #381 A R3′: this error with the condition `cause` latched in the fatal state named
    /// on it: on the developer line, and (ledger revision 3) as the `caused_by` link of its
    /// outcome, which its lifecycle failure records.
    pub(crate) fn with_latched_cause(mut self, cause: &Self) -> Self {
        self.lifecycle.latched_cause = Some((cause.code(), cause.operation()));
        self.lifecycle.caused_by = Some(cause.outcome());
        self
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.4; spec §5, the condition is the result): this
    /// device failure as the condition that ended its work, the handset's device link no longer
    /// `device`: `device_link_lost` on top with the handset's label and link state, and this
    /// failure, as it was, its `caused_by` link. The lost link explains the device failure, as
    /// an unreachable adb does (`instance_capture`): the projection keeps its code and
    /// is nonfatal, unless a resource close stayed unconfirmed. The instance, resources and
    /// diagnostics it carries stay as they were.
    pub(crate) fn into_device_link_lost(
        mut self,
        device_label: &str,
        state: actingcommand_contract::DeviceLinkState,
    ) -> Self {
        let cause = self.outcome();
        self.code = HostErrorCode::Registered(HostCode::DeviceLinkLost.into());
        let outcome = self
            .code_outcome()
            .device_label(device_label)
            .device_link_state(state);
        self.lifecycle.outcome_values = Some(outcome);
        self.lifecycle.notes.clear();
        self.lifecycle.caused_by = Some(cause);
        if self.lifecycle.resource_quiescence != Some(ResourceQuiescence::Unconfirmed) {
            self.projection.fatal = false;
        }
        self
    }

    /// This error with the failure behind it as the `caused_by` link of its outcome (ledger
    /// revision 3), in place of that failure's text.
    pub(crate) fn with_caused_by(mut self, cause: Outcome) -> Self {
        self.lifecycle.caused_by = Some(cause);
        self
    }

    pub(crate) fn with_related_failure(mut self, relation: &'static str, other: &Self) -> Self {
        if self.has_ppocr_diagnostics() || other.has_ppocr_diagnostics() {
            return self
                .with_complete_failure(RuntimeFailureRelation::DiagnosticArchive, other.clone());
        }
        self.lifecycle.diagnostics = self
            .lifecycle
            .diagnostics
            .with_related_stdio(other.diagnostics());
        if self.lifecycle.task_timing.is_none() {
            self.lifecycle.task_timing = other.lifecycle.task_timing.clone();
        }
        if self.lifecycle.capacity.is_none() {
            self.lifecycle.capacity = other.lifecycle.capacity.clone();
        }
        if self.code() == other.code()
            && self.operation() == other.operation()
            && self.diagnostics().native_detail() == other.diagnostics().native_detail()
        {
            return self;
        }
        let mut text = format!(
            "primary {} during {}; {relation} {} during {}",
            self.code(),
            self.operation(),
            other.code(),
            other.operation()
        );
        let details = [
            self.diagnostics().native_detail(),
            other.diagnostics().native_detail(),
        ];
        let count = details.iter().flatten().count();
        let budget = 1024usize.saturating_sub(text.len() + count * 3) / count.max(1);
        let mut truncated = false;
        for detail in details.into_iter().flatten() {
            let mut end = detail.text().len().min(budget);
            while !detail.text().is_char_boundary(end) {
                end -= 1;
            }
            truncated |= detail.truncated() || end < detail.text().len();
            text.push_str(" | ");
            text.push_str(&detail.text()[..end]);
        }
        self = self.with_native_detail(text);
        self.lifecycle.diagnostics = self.lifecycle.diagnostics.with_fresh_recording();
        if truncated && let Some(detail) = self.diagnostics().native_detail() {
            let detail = actingcommand_contract::LifecycleNativeDetail::new(detail.text(), true);
            self = self.with_native_failure_detail(detail);
        }
        self
    }
}

impl fmt::Debug for RuntimeHostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeHostError")
            .field("code", &self.code())
            .field("operation", &self.operation())
            .field("fatal", &self.is_fatal())
            .field(
                "incomplete_device_diagnostic_summary",
                &self.lifecycle.incomplete_device_diagnostic_summary,
            )
            .field("owner_probe", &self.lifecycle.owner_probe)
            .field("latched_cause", &self.lifecycle.latched_cause)
            .finish()
    }
}

impl fmt::Display for RuntimeHostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "runtime host error {} during {}",
            self.code(),
            self.operation()
        )?;
        if let Some((code, operation)) = self.lifecycle.latched_cause {
            write!(formatter, " cause={code} cause_operation={operation}")?;
        }
        if let Some(probe) = &self.lifecycle.owner_probe {
            write!(formatter, ": {probe}")?;
        }
        if let Some((code, operation)) = self.lifecycle.incomplete_device_diagnostic_summary {
            write!(
                formatter,
                "; device diagnostic summary incomplete: {code} during {operation}"
            )?;
        }
        Ok(())
    }
}

impl Error for RuntimeHostError {}

/// Whether a code received as a spelling (one an error relays) is one of the given registered
/// codes. The relayed spellings become [`Code`]s when A2c and A2d type their owners' codes.
pub(crate) fn spelled(spelling: &str, codes: &[Code]) -> bool {
    codes.iter().any(|code| code.as_str() == spelling)
}

/// #411 A51: where the host hands outcomes for the daemon's log at once (actingd writes them as
/// its daemon lines).
pub trait RuntimeDaemonReporter: Send + Sync {
    /// The first fatal condition the host latched, at the moment it latched (R4): the outcome a
    /// daemon line of the condition carries ([`RuntimeHostError::daemon_outcome`]). The close
    /// that follows may take long; the condition is in the log before it.
    fn fatal_latched(&self, outcome: &Outcome);

    /// A background step that a ledger read did not answer in time, or that its read stopped at
    /// its work budget, skipped (R3); the step runs again at its next tick.
    fn step_skipped(&self, outcome: &Outcome);

    /// #411 A67-R: a warning the host records in the ledger while it runs, at the moment it
    /// records it: `frame_store_budget_floor_applied` when the capture frame stores' budget
    /// enters the floor, at the start or at a refresh.
    fn warning_recorded(&self, outcome: &Outcome);

    /// #422 LN-7c R (`contracts/ledger-observer.md` §11.7): the ledger scrub's non-fatal finding
    /// about the derived frame index (`ledger_index_mismatch` of `verify_ledger_frame_refs`),
    /// once, when the host first sees it, with its developer text: what, where and
    /// `extent=untrusted`. Nothing is latched and the Runtime keeps running.
    fn ledger_index_finding(&self, _outcome: &Outcome, _developer: &str) {}

    /// Since 0.12.193 (`contracts/ledger-observer.md` §15): what a storage thread of the ledger
    /// said, when the host first sees it, with its developer text: a whole-file check that gave its
    /// read snapshot back (`ledger_whole_file_check_stopped`, info), and the start or the end of a
    /// stretch in which the write-ahead log is not copied back (`ledger_wal_checkpoint_failed`) or
    /// stays over its limit (`ledger_wal_over_limit`, again each time it doubled), both errors. At
    /// the close, a copy of the log it left behind (`ledger_close_timeout`, error). Since 0.12.196
    /// also, at each open, that the background check looks for its newest record and then how far it
    /// is (`ledger_check_progress` twice, info), the end of a round of it (`ledger_check_round_ended`, info) and, once a day, that none has ended
    /// for too long (`ledger_check_overdue`, a warning). Nothing is latched and the Runtime keeps
    /// running.
    fn ledger_storage(&self, _outcome: &Outcome, _developer: &str) {}

    /// The console's live view, S2 (the coordinator's rulings of 12-20 on S2, item 3): at each
    /// open and each end of a view, how many views are open and the bytes their surfaces map
    /// (`live_view_surface_mapped`, `live_view_surface_released`, with `count` and
    /// `mapped_bytes`): numbers only, nothing of a frame. Nothing is recorded or latched.
    fn live_view_memory(&self, _outcome: &Outcome) {}

    /// The console's live view, S6 (the coordinator's rulings of 12-20 on S6, items 6 and 7): a
    /// stream the Runtime manages for the live views opened, closed or failed, or its close left a
    /// resource not confirmed closed (`live_view_stream_opened`, `live_view_stream_closed`,
    /// `live_view_stream_failed`, `live_view_stream_unconfirmed`): the application's alias, a
    /// failure's code and step, and numbers; nothing of a frame and no device. Since 0.12.190 also
    /// an entry of `live_view.display_stream.instances` that does nothing, at the start and when an
    /// instruction sets the list (`config_live_view_stream_instance_unusable`). Nothing is recorded
    /// or latched.
    fn live_view_stream(&self, _outcome: &Outcome) {}
}

/// #411 A50: a capture open failure's cause as a token of the catalog vocabulary
/// `capture_open_cause`; `other` when the device backend could not tell. #503: the steps of a
/// paired open before the session's own report have their own tokens.
#[derive(Clone, Copy)]
struct CaptureOpenCauseToken(Option<actingcommand_device::CaptureOpenCause>);

impl VocabularyToken for CaptureOpenCauseToken {
    const VOCABULARY: &'static str = "capture_open_cause";

    fn token(self) -> &'static str {
        use actingcommand_device::CaptureOpenCause as Cause;
        match self.0 {
            Some(Cause::DisplayMissing) => "display_missing",
            Some(Cause::ConnectionFailed) => "connection_failed",
            Some(Cause::PortCheckFailed) => "port_check_failed",
            Some(Cause::ManagerVersionFailed) => "manager_version_failed",
            Some(Cause::ManagerVersionTimeout) => "manager_version_timeout",
            Some(Cause::VendorStdioBusy) => "vendor_stdio_busy",
            Some(Cause::ProbeFailed) => "probe_failed",
            Some(Cause::ProbeTimeout) => "probe_timeout",
            None => "other",
        }
    }
}

/// Workflow #479 F-3a: the cause of an iOS handset's capture through `acib` that took no frame:
/// `capture_ios_failed` with its one cause, `acib`'s word and its stage where it answered them.
/// Workflow #503 IOS-SHOT-RETRY: and how many children it asked (`attempts`) when more than one.
fn ios_capture_cause(failure: actingcommand_device::IosCaptureFailure) -> Outcome {
    let cause = Outcome::new(HostCode::CaptureIosFailed).ios_capture_problem(failure.problem);
    let cause = match failure.acib_problem {
        Some(word) => cause.acib_problem(word),
        None => cause,
    };
    let cause = match failure.acib_stage {
        Some(stage) => cause.acib_stage(stage),
        None => cause,
    };
    match failure.attempts {
        Some(attempts) => cause.attempts(attempts),
        None => cause,
    }
}

/// Workflow #479 IOS-APP: the cause of an iOS handset's application command through `acib` that
/// failed: `application_ios_failed` with its one cause, `acib`'s word and its stage where it
/// answered them.
fn ios_application_cause(failure: actingcommand_device::IosApplicationFailure) -> Outcome {
    let cause =
        Outcome::new(HostCode::ApplicationIosFailed).ios_application_problem(failure.problem);
    let cause = match failure.acib_problem {
        Some(word) => cause.acib_problem(word),
        None => cause,
    };
    match failure.acib_stage {
        Some(stage) => cause.acib_application_stage(stage),
        None => cause,
    }
}

/// Workflow #515 ACIPB-WIRE (`contracts/device-binding.md`, "The ACIPB backends"): the existing
/// code an ACIPB failure lands on by its cause: another writer's seat `device_in_use` (never a code
/// that climbs the ladder), a sleeping phone `device_asleep`, another application in front
/// `application_not_foreground`, a frame no longer the screen `capture_frame_stale`; fix round 1:
/// an input that rests on no committed frame `input_acipb_frame_required` and one this touch does
/// not perform `input_acipb_unsupported`, neither of a ladder class; `None` for a cause that keeps
/// the operation's own code.
pub(crate) fn acipb_landing_code(failure: &actingcommand_device::AcipbFailure) -> Option<Code> {
    use actingcommand_device::AcipbLanding;
    match failure.problem.landing() {
        AcipbLanding::InUse => Some(crate::codes::DeviceStateHostCode::InUse.code()),
        AcipbLanding::Asleep => {
            Some(actingcommand_device::codes::DeviceStateCode::DeviceAsleep.code())
        }
        AcipbLanding::NotInFront => Some(HostCode::ApplicationNotForeground.code()),
        AcipbLanding::FrameStale => {
            Some(actingcommand_device::StreamCaptureCode::CaptureFrameStale.code())
        }
        AcipbLanding::FrameRequired => Some(HostCode::InputAcipbFrameRequired.code()),
        AcipbLanding::Unsupported => Some(HostCode::InputAcipbUnsupported.code()),
        AcipbLanding::Kept => None,
    }
}

/// Workflow #515 ACIPB-WIRE: the values of an ACIPB failure on the code it landed on: its cause
/// (`acipb_problem`); the handset's label where that code requires it (`device_in_use`,
/// `device_asleep`); and, with `sizes` (on `capture_frame_invalid`), for a PNG picture whose size
/// is not its header's, the header's (`frame_width`, `frame_height`) and the picture's
/// (`picture_width`, `picture_height`).
fn acipb_values(
    outcome: Outcome,
    failure: &actingcommand_device::AcipbFailure,
    sizes: bool,
) -> Outcome {
    use actingcommand_device::AcipbLanding;
    let outcome = outcome.acipb_problem(failure.problem);
    let outcome = match failure.problem.landing() {
        AcipbLanding::InUse | AcipbLanding::Asleep => {
            outcome.device_label(failure.device_label.as_str())
        }
        AcipbLanding::NotInFront
        | AcipbLanding::FrameStale
        | AcipbLanding::FrameRequired
        | AcipbLanding::Unsupported
        | AcipbLanding::Kept => outcome,
    };
    match failure.sizes.filter(|_| sizes) {
        Some(sizes) => outcome
            .frame_width(sizes.header_width)
            .frame_height(sizes.header_height)
            .picture_width(sizes.picture_width)
            .picture_height(sizes.picture_height),
        None => outcome,
    }
}

/// Workflow #479 IOS-RUN: the cause of an iOS handset's input through `acib` that failed or was
/// refused: `input_ios_failed` with its one cause and `acib`'s word where it answered one.
/// Workflow #437 GROUP-PROBE (the coordinator's rulings of 12-05): of a failed `acib hid-probe`,
/// and the first of its parts that was not answered with `acib`'s words for it
/// (`acib_probe_part`), where the failure carries one.
fn ios_input_cause(failure: actingcommand_device::IosInputFailure) -> Outcome {
    let cause = Outcome::new(HostCode::InputIosFailed).ios_input_problem(failure.problem);
    let cause = match failure.acib_problem {
        Some(word) => cause.acib_problem(word),
        None => cause,
    };
    match failure.acib_probe_part {
        Some(part) => cause.acib_probe_part(part.token()),
        None => cause,
    }
}

/// #402 HS-3: why a paired Nemu open found no application index, as a token of the catalog
/// vocabulary `nemu_app_index_problem`.
#[derive(Clone, Copy)]
struct NemuAppIndexProblemToken(actingcommand_device::NemuAppIndexProblem);

impl VocabularyToken for NemuAppIndexProblemToken {
    const VOCABULARY: &'static str = "nemu_app_index_problem";

    fn token(self) -> &'static str {
        match self.0 {
            actingcommand_device::NemuAppIndexProblem::PackageNotInstalled => {
                "package_not_installed"
            }
            actingcommand_device::NemuAppIndexProblem::ApplicationNotRunning => {
                "application_not_running"
            }
            actingcommand_device::NemuAppIndexProblem::InfoUnavailable => "info_unavailable",
            actingcommand_device::NemuAppIndexProblem::InfoMalformed => "info_malformed",
        }
    }
}

/// #411 A50: the values of a failed capture open: its cause, and the application package and
/// the emulator instance index when the device backend knows them. Without a cause the backend's
/// own text, the outcome's foreign link, is the evidence of `other`. #503: a paired open's step
/// that failed also says how long it took (`elapsed_ms`).
fn capture_open_values(
    outcome: Outcome,
    failure: Option<&actingcommand_device::CaptureOpenFailure>,
) -> Outcome {
    let outcome =
        outcome.capture_open_cause(CaptureOpenCauseToken(failure.map(|failure| failure.cause)));
    let Some(failure) = failure else {
        return outcome;
    };
    let outcome = match &failure.application_id {
        Some(application_id) => outcome.application_id(application_id),
        None => outcome,
    };
    let outcome = match failure.instance_index {
        Some(instance_index) => outcome.instance_index(instance_index),
        None => outcome,
    };
    let outcome = match failure.elapsed {
        Some(elapsed) => outcome.elapsed_ms(elapsed),
        None => outcome,
    };
    // #503 NEMU-VER: a version read that gave no version the Nemu input accepts says which way
    // (`manager_version_problem`), the exit code of a program that exited with an error, and how
    // many reads the open made (`attempts`).
    let Some(version) = failure.manager_version else {
        return outcome;
    };
    let outcome = outcome
        .manager_version_problem(ManagerVersionProblemToken(version.problem))
        .attempts(version.attempts);
    match version.exit_code {
        Some(exit_code) => outcome.exit_code(exit_code),
        None => outcome,
    }
}

/// #503 NEMU-VER: which way a paired open's `MuMuManager version` read gave no version the Nemu
/// input accepts, as a token of the catalog vocabulary `manager_version_problem`.
#[derive(Clone, Copy)]
struct ManagerVersionProblemToken(actingcommand_device::ManagerVersionProblem);

impl VocabularyToken for ManagerVersionProblemToken {
    const VOCABULARY: &'static str = "manager_version_problem";

    fn token(self) -> &'static str {
        use actingcommand_device::ManagerVersionProblem as Problem;
        match self.0 {
            Problem::LaunchFailed => "launch_failed",
            Problem::ExitNonzero => "exit_nonzero",
            Problem::OutputInvalid => "output_invalid",
            Problem::JsonInvalid => "json_invalid",
            Problem::VersionMissing => "version_missing",
            Problem::BelowMinimum => "below_minimum",
            Problem::Timeout => "timeout",
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct FatalState {
    inner: Arc<Mutex<Option<RuntimeHostError>>>,
    shutdown: Arc<AtomicBool>,
    /// #411 A51: the daemon's log, which the first latched condition is handed to at once.
    reporter: Option<Arc<dyn RuntimeDaemonReporter>>,
    /// #422 LN-7c R: the scrub's finding about the derived frame index was reported.
    ledger_index_reported: Arc<AtomicBool>,
}

impl FatalState {
    /// #411 A51: a fatal state whose first latched condition goes to `reporter` at once.
    pub(crate) fn reporting_to(reporter: Option<Arc<dyn RuntimeDaemonReporter>>) -> Self {
        Self {
            reporter,
            ..Self::default()
        }
    }

    pub(crate) fn mark(&self, error: RuntimeHostError) -> RuntimeHostResult<()> {
        if !error.is_fatal() {
            return Err(RuntimeHostError::fatal(
                HostCode::NonfatalErrorMarkedFatal,
                HostLocation::MarkRuntimeFatal,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        let mut current = self.inner.lock().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::FatalStatePoisoned,
                HostLocation::MarkRuntimeFatal,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let first = current.is_none().then(|| error.daemon_outcome());
        if current.is_none() {
            *current = Some(error);
        }
        drop(current);
        self.shutdown.store(true, Ordering::Release);
        // #411 A51 (R4): the first latched condition is in the daemon's log at once, not only
        // after the close.
        if let (Some(outcome), Some(reporter)) = (first, self.reporter.as_ref()) {
            reporter.fatal_latched(&outcome);
        }
        Ok(())
    }

    /// #411 A51 (R3): hands a skipped background step's outcome to the daemon's log.
    pub(crate) fn report_skipped(&self, outcome: &Outcome) {
        if let Some(reporter) = self.reporter.as_ref() {
            reporter.step_skipped(outcome);
        }
    }

    /// #411 A67-R: hands a warning the host records to the daemon's log.
    pub(crate) fn report_warning(&self, outcome: &Outcome) {
        if let Some(reporter) = self.reporter.as_ref() {
            reporter.warning_recorded(outcome);
        }
    }

    /// The console's live view, S2: hands the views' memory at an open or an end of a view to the
    /// daemon's log (one line, numbers only).
    pub(crate) fn report_live_view_memory(&self, outcome: &Outcome) {
        if let Some(reporter) = self.reporter.as_ref() {
            reporter.live_view_memory(outcome);
        }
    }

    /// The console's live view, S6: hands an event of a stream managed for the views to the
    /// daemon's log (one line).
    pub(crate) fn report_live_view_stream(&self, outcome: &Outcome) {
        if let Some(reporter) = self.reporter.as_ref() {
            reporter.live_view_stream(outcome);
        }
    }

    /// #422 LN-7c R: hands the ledger scrub's non-fatal finding about its derived frame index to
    /// the daemon's log, once: its code and operation, and the developer text `operation=<operation>
    /// <detail>` (what, where and `extent=untrusted`). Nothing is latched.
    pub(crate) fn report_ledger_index_finding(
        &self,
        finding: &actingcommand_ledger::GlobalLedgerError,
    ) {
        if self.ledger_index_reported.swap(true, Ordering::AcqRel) {
            return;
        }
        self.hand_ledger_index_finding(finding);
    }

    /// Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): hands a non-fatal finding of the
    /// ledger's run index fill to the daemon's log the way a frame index finding goes, each one
    /// the ledger hands out (it says each cause once). Nothing is latched.
    pub(crate) fn report_run_facts_finding(
        &self,
        finding: &actingcommand_ledger::GlobalLedgerError,
    ) {
        self.hand_ledger_index_finding(finding);
    }

    /// Since 0.12.193 (`contracts/ledger-observer.md` §15): hands what a storage thread of the
    /// ledger said to the daemon's log, its outcome and its developer text. Nothing is latched.
    pub(crate) fn report_ledger_storage(&self, report: &actingcommand_ledger::LedgerStorageReport) {
        if let Some(reporter) = self.reporter.as_ref() {
            reporter.ledger_storage(&report.outcome, &report.developer);
        }
    }

    /// A ledger index finding's code and operation, and the developer text `operation=<operation>
    /// <detail>`, to the daemon's log.
    fn hand_ledger_index_finding(&self, finding: &actingcommand_ledger::GlobalLedgerError) {
        let (Some(reporter), Some(code)) = (self.reporter.as_ref(), Code::relayed(finding.code()))
        else {
            return;
        };
        let mut outcome = Outcome::new(code);
        if let Some(operation) = Location::relayed(finding.operation()) {
            outcome = outcome.operation(operation);
        }
        let developer = format!(
            "operation={} {}",
            finding.operation(),
            finding.detail().unwrap_or_default()
        );
        reporter.ledger_index_finding(&outcome, &developer);
    }

    /// The latched condition as the host answers a later request with it (Workflow #378 A6a,
    /// model section 2.3): [`RuntimeHostError::latched_answer`].
    pub(crate) fn answer(&self) -> RuntimeHostResult<Option<RuntimeHostError>> {
        Ok(self.current()?.map(RuntimeHostError::latched_answer))
    }

    pub(crate) fn current(&self) -> RuntimeHostResult<Option<RuntimeHostError>> {
        self.inner.lock().map(|value| value.clone()).map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::FatalStatePoisoned,
                HostLocation::ReadRuntimeFatal,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
    }

    pub(crate) fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
    }

    pub(crate) fn is_shutdown_requested(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }
}

/// A scheduler claim kind as a token of the catalog vocabulary `claim_kind` (the scheduler's
/// Q-2 kinds), so a record outcome can carry it as `holder_kind` (ledger revision 3).
#[derive(Clone, Copy)]
pub(crate) struct ClaimKindToken(pub(crate) actingcommand_scheduler::ClaimKind);

impl actingcommand_contract::outcome::VocabularyToken for ClaimKindToken {
    const VOCABULARY: &'static str = "claim_kind";

    fn token(self) -> &'static str {
        self.0.as_str()
    }
}
