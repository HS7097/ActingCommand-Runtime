// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): a `linear_steps` operation's
//! effect may be an external step, `"external": {"runner": "<id>", "args": [...], "max_ms": <ms>}`.
//! The run hands its instance to an external runner the machine's configuration names, for one
//! process that runs once and exits, and goes on by its own recognition afterwards. The kernel
//! admits the step and orders it; the runtime starts the process and lends the device
//! ([`super::ContainedTaskRuntime::run_external`]), the kernel never.
//!
//! Admission (`contained_task_linear_invalid`, each refusal its own `reason`, `operation=<id>`), in
//! this order, once the step's effect is known to be the external step alone: no retry
//! (`external_retry`), not optional (`external_optional`), no intermediate state
//! (`external_transition`), the runner's identifier of the configuration's form
//! (`external_runner`), `max_ms` from 1 to 1800000 and below the task timeout (`external_max_ms`),
//! then each argument in its order ([`read_argument`]). Its `from` is a page, never `any`, and its
//! destination may be its `from`; a loop or an `again` block holding it is refused by their own
//! rules (`loop_member`, `again_member`).
//!
//! An argument is a literal or exactly one placeholder of a closed set ([`ExternalArgument`]); the
//! kernel reads the spelling and resolves no value, which the runtime gives. `{pack_file:<path>}`
//! is not built in this build (`external_pack_file`): a package does carry any data file at any
//! path, sealed into its content hash, but its admission keeps none of its files' bytes and a
//! package in a ZIP or JSON container has no file on disk, so nothing could give the runner a path
//! whose bytes are the ones admitted.
//!
//! A run asks its runtime, after `RunStarted` and before any capture, input or effect intent,
//! whether the configuration names each runner the package's external steps name (K4,
//! [`super::ContainedTaskRuntime::external_runner_support`]); one it does not refuses the run there
//! with `external_runner_unknown`. A runtime without external runners (the offline simulation, a
//! fixture) names none.
//!
//! Fix round 1: a package with an external step is no prerequisite, return-home or entry recovery
//! package ([`EXTERNAL_STEP`]): a layer runs to its dependent package's entry, and lends the instance
//! to no runner on the way. Fix round 2: nor is it a startup package or a ladder rung
//! ([`EXTERNAL_STEP`] again), nor a recognition maintenance package (the reader problem
//! `external_step`): an external step runs only in the run's own package, one a catalog task's
//! dispatch or a direct run names, never in a run the Runtime starts for its own ends.
//!
//! Workflow #501 S4 (the host's half): a `{var:<name>}` argument names a `choice` or an `integer`
//! variable; one naming a `switch` or an `ordered` variable is refused at admission
//! (`external_variable_type`), the most cautious filling there is: such a value has no one text an
//! argument could carry without a rule of its own. A runner's support may also answer that a file
//! of it does not pass its check now ([`ExternalRunnerSupport::HashMismatch`]), so the host can
//! refuse the run before any layer of it runs (`PreparedContainedTask::refuse_unready_runners`).
//! The runtime's answer may also be an argument it refused once filled, a stream that broke the
//! line protocol after the handshake, or a wait for the process that failed.
//!
//! Workflow #501 P2 (the host of the `proxy` form): the answer may also be a `proxy` runner on an
//! instance whose backend that form does not serve, or a `proxy` process's input that named
//! another frame than the last one handed to it; a gate of the run that refused one of its
//! requests ends the call with the runtime's error, as a stop does. Fix round 1: the runner's
//! support may answer the first of these already
//! ([`ExternalRunnerSupport::ProxyBackendUnsupported`]), so such a run is refused before any of
//! its layers runs, with the same code.

use super::{ContainedTaskError, TaskControl, TaskOperation};
use crate::codes::{ExecutionKernelCode, ExternalHandshakeFailure, ExternalRunStage};
use actingcommand_contract::VariableKind;
use actingcommand_contract::codes::{ExternalProxyCode, SharedCode};
use actingcommand_contract::external_proxy::Refusal;
use actingcommand_contract::outcome::{Code, FileState, IoKind, Outcome};
use serde::Deserialize;
use std::time::Duration;

/// The operation member that declares an external step.
pub(super) const EXTERNAL_MEMBER: &str = "external";

/// Fix round 1 (the coordinator's ruling): the incompatibility word of a package whose step plan
/// holds an external step, which is no prerequisite, return-home or entry recovery package
/// (`contained_task_prerequisite_incompatible`, `reason=external_step`); fix round 2: nor a startup
/// package or ladder rung (the `startup` use's `reason=external_step`).
pub(super) const EXTERNAL_STEP: &str = "external_step";

/// The longest a runner's identifier is, in bytes (lowercase ASCII letters, digits and `_`).
const MAX_RUNNER_BYTES: usize = 32;

/// The longest an external step may run: the longest task timeout.
const MAX_EXTERNAL_MS: u64 = super::MAX_TASK_TIMEOUT_MS;

/// What names a place on another machine: no argument holds it.
const URL_MARK: &str = "://";

/// The prefixes of the two placeholders that carry a name.
const VARIABLE_PREFIX: &str = "var:";
const PACK_FILE_PREFIX: &str = "pack_file:";

const LINEAR_EXTERNAL_UNSUPPORTED: Code =
    ExecutionKernelCode::ContainedTaskLinearExternalUnsupported.code();
// The contract's shared codes, which the configuration's recheck of a runner emits too.
const RUNNER_UNKNOWN: Code = SharedCode::ExternalRunnerUnknown.code();
const RUNNER_HASH_MISMATCH: Code = SharedCode::ExternalRunnerHashMismatch.code();
const RUN_UNSUPPORTED_BACKEND: Code = ExecutionKernelCode::ExternalRunUnsupportedBackend.code();
const RUN_SPAWN_FAILED: Code = ExecutionKernelCode::ExternalRunSpawnFailed.code();
const RUN_HANDSHAKE_FAILED: Code = ExecutionKernelCode::ExternalRunHandshakeFailed.code();
const RUN_TIMED_OUT: Code = ExecutionKernelCode::ExternalRunTimedOut.code();
const RUN_EXIT_NONZERO: Code = ExecutionKernelCode::ExternalRunExitNonzero.code();
// Workflow #501 S4.
const RUN_ARGUMENT_REFUSED: Code = ExecutionKernelCode::ExternalRunArgumentRefused.code();
const RUN_WAIT_FAILED: Code = ExecutionKernelCode::ExternalRunWaitFailed.code();
const PROTOCOL_INVALID: Code = ExternalProxyCode::ExternalProxyProtocolInvalid.code();
// Workflow #501 P2.
const PROXY_BACKEND_UNSUPPORTED: Code = ExternalProxyCode::ExternalProxyBackendUnsupported.code();
const PROXY_INPUT_FRAME_STALE: Code = ExternalProxyCode::ExternalProxyInputFrameStale.code();

/// The `external` effect of a `linear_steps` operation as the package writes it. The declaration
/// gate holds its shape; admission its values ([`Self::admit`]).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TaskExternalEffect {
    runner: String,
    /// Absent or `null`: no argument.
    #[serde(default)]
    args: Option<Vec<String>>,
    max_ms: u64,
}

/// Workflow #501 S3: one argument of an external step as admission read it, in the order the
/// package writes them, after the runner's own fixed arguments of the configuration. A literal is
/// handed as it is; a placeholder is the runtime's to fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalArgument {
    /// A text the package writes, holding no `{`, `}` and no `://`.
    Literal(String),
    /// `{adb_path}`: the adb of the instance's binding.
    AdbPath,
    /// `{device_address}`: the address of the instance's device on that adb.
    DeviceAddress,
    /// `{work_dir}`: the runner's working directory, the state root's private one of the runner.
    WorkDir,
    /// `{var:<name>}`: the current value of the variable `<name>`, one the package declares.
    Variable(String),
}

/// Workflow #501 S3: what a run asks its runtime to run for one external step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalStepRequest {
    /// The step's operation id.
    pub operation_label: String,
    /// The runner's identifier, as the package names it and the configuration lists it.
    pub runner: String,
    /// The step's arguments, in the package's order.
    pub arguments: Vec<ExternalArgument>,
    /// The longest the process may run, the step's `max_ms`.
    pub max: Duration,
}

/// Workflow #501 S3 (K4): whether the runtime's configuration names a runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalRunnerSupport {
    /// The configuration names it.
    Configured,
    /// It names no runner of that identifier.
    Unknown,
    /// Workflow #501 S4: it names the runner, and a file of it does not pass its check now (the
    /// configuration's recheck): `file` its place (0 the program, n the n-th entry of its files)
    /// and `state` how, as [`ExternalStepAnswer::HashMismatch`] carries them.
    HashMismatch { file: usize, state: FileState },
    /// Workflow #501 P2 fix round 1: it names the runner, its `device_access` is `proxy`, and the
    /// run's instance is one that form is not served on (a handset), as
    /// [`ExternalStepAnswer::ProxyBackendUnsupported`] says at the step.
    ProxyBackendUnsupported,
    /// Since 0.12.194 (`contracts/linear-steps.md`, "The adb guard"): the adb guard the runtime
    /// hands external programs in place of adb is not where it belongs, cannot be read or is not
    /// the one of the installed Tools (`state`), so no external step runs.
    AdbGuardUnready { state: FileState },
}

/// Workflow #501 S3: how the runtime's run of an external step ended. A stop of the run (its
/// deadline, the client, a person's pause, a blackout, the host's shutdown) is no answer: it ends
/// the call with the runtime's error, the run's existing stop path. What the runtime keeps of the
/// process for its own records (how long it ran, its output) stays with the runtime: no record the
/// kernel hands it carries a member of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalStepAnswer {
    /// The runtime runs no external step.
    Unsupported,
    /// The process exited by itself with `exit_code`; 0 says it did what it was asked.
    Exited { exit_code: i32 },
    /// The process did not exit within the step's `max_ms`; the runtime ended it and every process
    /// it started.
    TimedOut,
    /// The process could not be started. Workflow #501 S4 fix round 1: `stage` where the start
    /// stopped, `os_error` the system's error when it gave one.
    SpawnFailed {
        stage: ExternalRunStage,
        os_error: Option<u32>,
    },
    /// The process started and did not answer the runtime's handshake as its rule says within its
    /// time; the runtime ended it and every process it started, and lent nothing further.
    /// Workflow #501 S4 fix round 1: `reason` how it failed, `exit_code` when the process exited
    /// before it.
    HandshakeFailed {
        reason: ExternalHandshakeFailure,
        exit_code: Option<i32>,
    },
    /// The configuration names no runner of the request's identifier.
    RunnerUnknown,
    /// The runner's program, or a file the configuration registers for it, is missing, cannot be
    /// read or its hash is not the configured one: `file` its place (0 the program, n the n-th
    /// entry of the runner's files, never its path) and `state` how, as the configuration's
    /// recheck names them.
    HashMismatch { file: usize, state: FileState },
    /// The instance's backend gives no adb path or device address that an argument names.
    BackendUnsupported,
    /// Workflow #501 S4: the argument at `index` (its place among the step's own arguments, from
    /// 0) holds `://` once filled, or its variable's value is no text an argument takes; nothing
    /// was started.
    ArgumentRefused { index: usize },
    /// Workflow #501 S4: after its handshake the process sent what the line protocol does not take
    /// there (`refusal`, the codec's reason); the runtime ended it and every process it started.
    ProtocolInvalid { refusal: Refusal },
    /// Workflow #501 S4: the wait for the started process, or for what it wrote, failed while it
    /// ran; the runtime ended it and every process it started and found none left. Fix round 1:
    /// `stage` which of the two (`wait`, `read`), and the system's error: its number `os_error`
    /// when it gave one, else its kind `io_kind` when it gave one.
    WaitFailed {
        stage: ExternalRunStage,
        os_error: Option<u32>,
        io_kind: Option<IoKind>,
    },
    /// Workflow #501 P2: the runner reaches the device through the run (`proxy`), and the
    /// instance's backend is one that form does not serve (a handset); nothing was started.
    ProxyBackendUnsupported,
    /// Workflow #501 P2: a `proxy` process asked for an input that names another frame than the
    /// last one the runtime handed it (or names one before any was handed); the runtime answered
    /// it `refused`, sent nothing, and ended it and every process it started.
    InputFrameStale,
}

/// An admitted external step: its runner, its arguments and its limit.
pub(super) struct LinearExternal {
    runner: String,
    arguments: Vec<ExternalArgument>,
    max: Duration,
}

impl TaskExternalEffect {
    /// Workflow #501 S4: the runner's identifier as the package writes it.
    pub(super) fn runner(&self) -> &str {
        &self.runner
    }

    /// Admission of the external step `operation` of a task whose control is `control` (K1 to K3;
    /// the order of the module's header); a refusal is built by `invalid`, the step plan's own.
    pub(super) fn admit(
        &self,
        operation: &TaskOperation,
        control: &TaskControl,
        invalid: impl Fn(&'static str, Option<&TaskOperation>) -> ContainedTaskError,
    ) -> Result<LinearExternal, ContainedTaskError> {
        let refuse = |reason: &'static str| invalid(reason, Some(operation));
        if operation.retryable.is_some()
            || operation.max_attempts.is_some()
            || operation.retry_interval_ms.is_some()
        {
            return Err(refuse("external_retry"));
        }
        if operation.optional.is_some() {
            return Err(refuse("external_optional"));
        }
        if operation.transition.is_some() {
            return Err(refuse("external_transition"));
        }
        if !runner_valid(&self.runner) {
            return Err(refuse("external_runner"));
        }
        if self.max_ms == 0
            || self.max_ms > MAX_EXTERNAL_MS
            || self.max_ms >= control.task_timeout().milliseconds
        {
            return Err(refuse("external_max_ms"));
        }
        let arguments = self
            .args
            .iter()
            .flatten()
            .map(|written| read_argument(written, control, &refuse))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(LinearExternal {
            runner: self.runner.clone(),
            arguments,
            max: Duration::from_millis(self.max_ms),
        })
    }
}

/// A runner's identifier of the configuration's form: 1 to 32 bytes of lowercase ASCII letters,
/// digits and `_`.
pub(super) fn runner_valid(runner: &str) -> bool {
    (1..=MAX_RUNNER_BYTES).contains(&runner.len())
        && runner
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// One element of an external step's `args` (K2), or its refusal, which `refuse` builds from its
/// `reason` (the step plan's own `contained_task_linear_invalid`, naming the step): one that holds
/// `://` anywhere (`external_url`); one written `{...}` is a placeholder of the closed set, a
/// `{var:<name>}` naming a variable `control` does not declare being `external_variable`, one
/// naming a `switch` or an `ordered` variable `external_variable_type` (Workflow #501 S4: only a
/// `choice` or an `integer` variable has one text an argument carries), and a
/// `{pack_file:<path>}` `external_pack_file` (not built), any other `external_argument`; every other
/// element is a literal, which holds no `{` or `}` (`external_argument`: a placeholder is the whole
/// element, never a part of one).
fn read_argument(
    written: &str,
    control: &TaskControl,
    refuse: &dyn Fn(&'static str) -> ContainedTaskError,
) -> Result<ExternalArgument, ContainedTaskError> {
    if written.contains(URL_MARK) {
        return Err(refuse("external_url"));
    }
    let Some(inner) = written
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        if written.contains(['{', '}']) {
            return Err(refuse("external_argument"));
        }
        return Ok(ExternalArgument::Literal(written.to_owned()));
    };
    match inner {
        "adb_path" => Ok(ExternalArgument::AdbPath),
        "device_address" => Ok(ExternalArgument::DeviceAddress),
        "work_dir" => Ok(ExternalArgument::WorkDir),
        _ => {
            if let Some(name) = inner.strip_prefix(VARIABLE_PREFIX) {
                match control
                    .variables
                    .iter()
                    .find(|variable| variable.name == name)
                    .map(|variable| &variable.kind)
                {
                    Some(VariableKind::Choice { .. } | VariableKind::Integer { .. }) => {
                        Ok(ExternalArgument::Variable(name.to_owned()))
                    }
                    Some(VariableKind::Switch { .. } | VariableKind::Ordered { .. }) => {
                        Err(refuse("external_variable_type"))
                    }
                    None => Err(refuse("external_variable")),
                }
            } else if inner.starts_with(PACK_FILE_PREFIX) {
                Err(refuse("external_pack_file"))
            } else {
                Err(refuse("external_argument"))
            }
        }
    }
}

impl LinearExternal {
    /// The runner's identifier.
    pub(super) fn runner(&self) -> &str {
        &self.runner
    }

    /// What the step of `operation_label` asks its runtime to run.
    pub(super) fn request(&self, operation_label: &str) -> ExternalStepRequest {
        ExternalStepRequest {
            operation_label: operation_label.to_owned(),
            runner: self.runner.clone(),
            arguments: self.arguments.clone(),
            max: self.max,
        }
    }

    /// The detail every end of the step names, its operation and its runner, which a failure
    /// identity keeps (`contracts/policy-suspension.md`, "detail′").
    pub(super) fn detail(&self, operation_label: &str) -> String {
        format!("operation={operation_label} runner={}", self.runner)
    }

    /// The values every end of the step carries: `code`, its operation and its runner.
    pub(super) fn values(&self, code: Code, operation_label: &str) -> Outcome {
        Outcome::new(code)
            .pack_operation_id(operation_label)
            .external_runner(self.runner.as_str())
    }

    /// The run's end with `code` at the step of `operation_label`, its detail and its values.
    fn ended(&self, code: Code, operation_label: &str) -> ContainedTaskError {
        ContainedTaskError::with_detail(code, self.detail(operation_label))
            .with_values(self.values(code, operation_label))
    }

    /// K4: the configuration names no runner of this step's identifier (`external_runner_unknown`).
    pub(super) fn unknown_runner(&self, operation_label: &str) -> ContainedTaskError {
        self.ended(RUNNER_UNKNOWN, operation_label)
    }

    /// Workflow #501 P2 fix round 1: this step's runner is a `proxy` one and the run's instance a
    /// handset (`external_proxy_backend_unsupported`), as the step's own answer ends it.
    pub(super) fn proxy_backend_unsupported(&self, operation_label: &str) -> ContainedTaskError {
        self.ended(PROXY_BACKEND_UNSUPPORTED, operation_label)
    }

    /// Since 0.12.194: the adb guard is not ready (`external_run_spawn_failed` at the stage
    /// `adb_guard`, naming the guard's state), so nothing of the run starts.
    pub(super) fn adb_guard_unready(
        &self,
        operation_label: &str,
        state: FileState,
    ) -> ContainedTaskError {
        self.ended_with(
            RUN_SPAWN_FAILED,
            operation_label,
            self.values(RUN_SPAWN_FAILED, operation_label)
                .external_run_stage(ExternalRunStage::AdbGuard)
                .state(state),
        )
    }

    /// Workflow #501 S4: the file at `file` of this step's runner does not pass its check
    /// (`external_runner_hash_mismatch`, naming the file's place and its state).
    pub(super) fn hash_mismatch(
        &self,
        operation_label: &str,
        file: usize,
        state: FileState,
    ) -> ContainedTaskError {
        ContainedTaskError::with_detail(RUNNER_HASH_MISMATCH, self.detail(operation_label))
            .with_values(
                self.values(RUNNER_HASH_MISMATCH, operation_label)
                    .external_runner_file(file)
                    .state(state),
            )
    }

    /// The run's end the runtime's `answer` gives the step of `operation_label`: none for an exit
    /// with 0, which goes on to the step's arrival; every other answer ends the step and the run
    /// with its own code (an exit with another code naming that code in its detail and its values,
    /// so that two exit codes are two failure identities; a run to the limit naming the limit; a
    /// file that does not match naming its place and its state in its values).
    pub(super) fn failure(
        &self,
        operation_label: &str,
        answer: ExternalStepAnswer,
    ) -> Option<ContainedTaskError> {
        let code = match answer {
            ExternalStepAnswer::Exited { exit_code: 0 } => return None,
            ExternalStepAnswer::Exited { exit_code } => {
                return Some(
                    ContainedTaskError::with_detail(
                        RUN_EXIT_NONZERO,
                        format!("{} exit_code={exit_code}", self.detail(operation_label)),
                    )
                    .with_values(
                        self.values(RUN_EXIT_NONZERO, operation_label)
                            .exit_code(exit_code),
                    ),
                );
            }
            ExternalStepAnswer::TimedOut => {
                return Some(
                    ContainedTaskError::with_detail(RUN_TIMED_OUT, self.detail(operation_label))
                        .with_values(
                            self.values(RUN_TIMED_OUT, operation_label)
                                .timeout_ms(self.max),
                        ),
                );
            }
            ExternalStepAnswer::HashMismatch { file, state } => {
                return Some(self.hash_mismatch(operation_label, file, state));
            }
            // Workflow #501 S4: the refused argument's place is a value; the codec's reason of a
            // broken stream is a fragment of the detail, so two reasons are two failure
            // identities.
            ExternalStepAnswer::ArgumentRefused { index } => {
                return Some(
                    ContainedTaskError::with_detail(
                        RUN_ARGUMENT_REFUSED,
                        format!("{} argument={index}", self.detail(operation_label)),
                    )
                    .with_values(
                        self.values(RUN_ARGUMENT_REFUSED, operation_label)
                            .index(index),
                    ),
                );
            }
            ExternalStepAnswer::ProtocolInvalid { refusal } => {
                return Some(
                    ContainedTaskError::with_detail(
                        PROTOCOL_INVALID,
                        format!(
                            "{} reason={}",
                            self.detail(operation_label),
                            refusal.as_str()
                        ),
                    )
                    .with_values(self.values(PROTOCOL_INVALID, operation_label)),
                );
            }
            // Workflow #501 S4 fix round 1: where a start or a wait stopped, how a handshake failed,
            // and the system's error or the exit code, are values; the detail keeps its two
            // fragments, so the failure identity stays one per step and runner.
            ExternalStepAnswer::SpawnFailed { stage, os_error } => {
                let values = self
                    .values(RUN_SPAWN_FAILED, operation_label)
                    .external_run_stage(stage);
                return Some(self.ended_with(
                    RUN_SPAWN_FAILED,
                    operation_label,
                    match os_error {
                        Some(number) => values.os_error(number),
                        None => values,
                    },
                ));
            }
            ExternalStepAnswer::HandshakeFailed { reason, exit_code } => {
                let values = self
                    .values(RUN_HANDSHAKE_FAILED, operation_label)
                    .external_handshake_failure(reason);
                return Some(self.ended_with(
                    RUN_HANDSHAKE_FAILED,
                    operation_label,
                    match exit_code {
                        Some(code) => values.exit_code(code),
                        None => values,
                    },
                ));
            }
            ExternalStepAnswer::WaitFailed {
                stage,
                os_error,
                io_kind,
            } => {
                let mut values = self
                    .values(RUN_WAIT_FAILED, operation_label)
                    .external_run_stage(stage);
                if let Some(number) = os_error {
                    values = values.os_error(number);
                }
                if let Some(kind) = io_kind {
                    values = values.io_kind(kind);
                }
                return Some(self.ended_with(RUN_WAIT_FAILED, operation_label, values));
            }
            ExternalStepAnswer::Unsupported => LINEAR_EXTERNAL_UNSUPPORTED,
            ExternalStepAnswer::RunnerUnknown => RUNNER_UNKNOWN,
            ExternalStepAnswer::BackendUnsupported => RUN_UNSUPPORTED_BACKEND,
            // Workflow #501 P2: each its own code, the step's detail and values.
            ExternalStepAnswer::ProxyBackendUnsupported => PROXY_BACKEND_UNSUPPORTED,
            ExternalStepAnswer::InputFrameStale => PROXY_INPUT_FRAME_STALE,
        };
        Some(self.ended(code, operation_label))
    }

    /// The run's end with `code` at the step of `operation_label`, its detail and `values`.
    fn ended_with(&self, code: Code, operation_label: &str, values: Outcome) -> ContainedTaskError {
        ContainedTaskError::with_detail(code, self.detail(operation_label)).with_values(values)
    }
}
