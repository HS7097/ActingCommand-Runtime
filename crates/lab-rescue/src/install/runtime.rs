// SPDX-License-Identifier: AGPL-3.0-only

//! What `actingctl install` reads from and asks of the root's Runtime (Workflow #421 INST-2;
//! `contracts/install-cli.md`, "Formal stop, start and the hold"), behind one seam: its status
//! (the owner, the pauses, what each instance holds), the configuration facts (the run-time
//! instructions in effect and where each parameter comes from), the latest evaluation's plan, a
//! pause with its drain, a resume of exactly the pause it saw, the formal close, the report of
//! its own start, and the watchdog's manual start with its readiness probe. Production is
//! [`SystemRuntime`] over `actingcommand-runtime-client` and the watchdog's start; the tests
//! (`gate_inst2_*`) use a fake Runtime.

use super::instance_hot::{Member, Owner, Pause, Reply, View};
use crate::watchdog::decide::{Journal as OwnerJournal, LiveOwner, OwnerLock};
use crate::watchdog::observe;
use crate::watchdog::start::{self, StartedProcess, Target, TickSeams};
use actingcommand_contract::codes::ReceiptCode;
use actingcommand_contract::outcome::{Category, CodeStr, Detail, IoOp, Outcome};
use actingcommand_contract::{
    CONFIG_OVERRIDES_FACT_KEY, CONFIG_PARAMETERS_FACT_PREFIX, CONFIG_SELECTION_FACT_KEY,
    CONFIG_START_FACT_KEY, ContainedRunState, ControlGateCode, DEVICE_LINK_FACT_KEY,
    ExternalDeviceAccess, FactScalar, FactValue, InstanceChange, InstanceId, InstancePauseStage,
    MAX_QUERY_RUNS_ROWS, OwnerEpoch, QueryRunsCoverageState, QueryRunsRequest, QueryRunsRow,
    RequestId, RuntimeControlPlaneStatus, RuntimeFactRecord, RuntimeFactScope, RuntimeReceiptState,
    RuntimeResult, ScheduleCandidateEligibility, SchedulingPauseExpectation, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope, SchedulingResumeSelfCheck,
};
use actingcommand_contract::{
    CorrelationId, HandsetBindingExpectation, HandsetBindingTarget, HandsetGroupBindingExpectation,
    TerminalEvent,
};
use actingcommand_lab_ops::devices::{self, BindingSnapshot, BindingWriter, PreparedBinding};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_client::{
    ClientCode, InstallInstanceWrite, RuntimeClient, RuntimeClientError, SchedulingPauseAnswer,
};
use actingcommand_runtime_client::{HandsetBindingTerminal, PreparedHandsetBinding};
use actingcommand_runtime_config::EXTERNAL_RUNNERS;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// #480 PG-2c (register §1.472; `contracts/scheduling-pause.md`, "Two modes"): the mode of every
/// pause the rescue module's hold sends (the instance pauses of a deploy, a rollback, a `down`, a
/// placement and an instance's addition, and the global pause of the addition): a tool's hold,
/// quiet or nothing within its drain and the grace (a pause that meets anything still in the way
/// past them fails and is lifted, and a shutdown lifts it), set in code and never a parameter.
/// HOLD-WAIT: such a hold asks no run to stop; a run still in flight past its drain and the grace
/// fails it (`scheduling_pause_drain_incomplete`, `count` the runs) and goes on, so every operation
/// that pauses with it ends refused at its pause step, before anything changed, its hold handed
/// back. The pause of the instance an `instance add` added (`pause_added`) is sent with it too.
pub(crate) const HOLD_PAUSE_MODE: SchedulingPauseMode = SchedulingPauseMode::QuietOrLift;

/// #480 PG-2c fix round 1 (item 9): the result of a hold's pause, read with its receipt's outcome. A
/// pause answered Completed whose outcome has a cause (`scheduling_pause_standing`,
/// `scheduling_pause_kept_at_shutdown`, `scheduling_pause_lifted_by_resume`:
/// `actingcommand_lab_ops::scheduling::answered_unquiet`) did not get its instance quiet. That
/// cannot happen with `quiet_or_lift`, which a Runtime answers all or nothing, and is refused loudly
/// if it does. Fix round 2 (item 3, one code, one cause): `scheduling_hold_not_quiet`, its values
/// what the receipt said (`actingcommand_lab_ops::scheduling::hold_not_quiet`), the failure of the
/// hold's pause (the step's `runtime_stop_failed`); the pause it answered stands.
pub(crate) fn quiet_hold(answer: SchedulingPauseAnswer) -> Result<RuntimeResult, Outcome> {
    match actingcommand_lab_ops::scheduling::hold_not_quiet(&answer) {
        Some(failure) => Err(failure),
        None => Ok(answer.result),
    }
}

/// #480 PG-2c fix round 2 (item 2): why an instance pause of the hold did not leave its instance
/// paused and quiet, as the pause step must tell them apart: a pause sent again after `Stands`
/// would meet `scheduling_already_paused`, which would replace the true cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PauseFailed {
    /// No request was sent, or the Runtime denied it before setting the pause.
    Failed(Outcome),
    /// No matching receipt or the Runtime failed after admission. A pause may still stand.
    Unanswered(Outcome),
    /// The Runtime answered the pause before its instance was quiet ([`quiet_hold`]:
    /// `scheduling_hold_not_quiet`): the pause it answered stands.
    Stands(Outcome),
}

impl PauseFailed {
    /// The failure's outcome, whichever it is.
    pub(crate) fn into_outcome(self) -> Outcome {
        match self {
            Self::Failed(outcome) | Self::Unanswered(outcome) | Self::Stands(outcome) => outcome,
        }
    }
}

/// One scheduling pause as a status read shows it: its reason (a pause reason name, never a
/// code) and its revision. PAUSE-EXPIRY fix round 1: and its deadline when it has one (a tool's or
/// an agent's hold that ends by itself, `runtime-client` 28), which the hold never borrows; absent,
/// and so in no record or answer, for every other pause.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PauseSeen {
    pub(crate) reason: SchedulingPauseReason,
    pub(crate) revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expires_at_unix_ms: Option<u64>,
    /// PLACE-OWN-PAUSE: an instance pause at its last stage, `released`: its runs have ended and its
    /// device is handed back. `false` at an earlier stage and for the global pause, which has none.
    /// No record or answer lists it.
    #[serde(skip)]
    pub(crate) released: bool,
}

/// One registered instance as a status read shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct InstanceSeen {
    pub(crate) alias: String,
    pub(crate) pause: Option<PauseSeen>,
    /// A lease is held: a run (or a client) uses the device now.
    pub(crate) lease_active: bool,
    /// Lease requests waiting in the instance's queue.
    pub(crate) queued_requests: u32,
    /// PLACE-OWN-PAUSE: the device is given to no request at all now, whatever its kind: it is in its
    /// takeover cooldown, or held for another instance's unconfirmed close. No answer lists it.
    #[serde(skip)]
    pub(crate) device_withheld: bool,
    /// Workflow #434 LAB-3: the game the instance is bound to, as its status names it; the
    /// rescue module's `place` holds the instances of the bundle's game. No answer of the
    /// installer lists it.
    #[serde(skip)]
    pub(crate) game: Option<String>,
}

/// The answering Runtime as a status read shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RuntimeSeen {
    pub(crate) owner_epoch: String,
    pub(crate) pid: u32,
    pub(crate) started_at_unix_ms: u64,
    pub(crate) global_pause: Option<PauseSeen>,
    pub(crate) instances: Vec<InstanceSeen>,
}

impl RuntimeSeen {
    pub(crate) fn instance(&self, alias: &str) -> Option<&InstanceSeen> {
        self.instances
            .iter()
            .find(|instance| instance.alias == alias)
    }
}

/// The configuration facts of the Runtime: each run-time instruction in effect, `(config_key,
/// value_json)` in key order, and where each parameter's value comes from (`explicit`,
/// `default`, `discovered`, `instruction`), by key. Workflow #454 (register §1.348): and what its
/// own start found, the `config.start` fact's row `{owner_epoch, first_start, tagged_state}`
/// (`start_row`); `None` when the Runtime records none (a build before 0.12.59). Workflow #479
/// INST-H fix round 1: and the rows of `host.config_overrides` whole, each field as its fact scalar
/// (`{type, value}`), as a start restores them (`instruction_rows`), which the Lab hands to
/// check-config's `--instructions` and never prints. Workflow #513 B1-2: and the configuration file
/// the Runtime uses, the `config_sha256` (`sha256:<hex>`) of its `config.selection` fact's row
/// (`selection`; `None` when it records none). Workflow #513 B1-H2: and, from the same snapshot,
/// each bound handset's link (`links`: the `device.link` instance fact's state by instance id,
/// `contracts/runtime-fact-store.md`; an instance with none is not listed). Fix round 1: read from
/// the snapshot's records by [`config_seen`], the key the contract's, which the runtime host writes
/// by. Workflow #513 B1-3b (the coordinator's ruling 93): and the aliases the held pauses' fact
/// (`host.scheduling_pause`, [`SCHEDULING_PAUSE_FACT_KEY`]) has an instance row of (`paused`), the
/// pause table a removal's checks find no row of its alias in; fix round 1 (ruling 102): `None`
/// when the snapshot holds no such fact or one whose shape does not read ([`pause_rows`]), which
/// fails that check as unread. External runners E3: and the section `external_runners` in effect, as
/// the file wrote it (the value of its row of the top-level parameters' fact); `None` when no row
/// names it, a configuration without the section, or its value does not read as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ConfigSeen {
    pub(crate) instructions: Vec<(String, String)>,
    pub(crate) sources: BTreeMap<String, String>,
    pub(crate) start: Option<Value>,
    pub(crate) instruction_rows: Vec<Value>,
    pub(crate) selection: Option<String>,
    pub(crate) links: BTreeMap<String, String>,
    pub(crate) paused: Option<BTreeSet<String>>,
    pub(crate) external_runners: Option<Value>,
}

/// Workflow #513 B1-3b: the runtime fact of the held scheduling pauses (`contracts/scheduling-pause.md`,
/// "Persistence and expiry"; scope Runtime, a record list, one row per held pause, an instance's
/// row naming it by `instance_alias`), as the runtime host writes it.
pub(crate) const SCHEDULING_PAUSE_FACT_KEY: &str = "host.scheduling_pause";
/// The members of a pause row that say its scope (`instance` or `global`) and name its instance
/// (absent on the global pause's row).
const PAUSE_ROW_SCOPE: &str = "scope";
const PAUSE_ROW_ALIAS: &str = "instance_alias";

/// Workflow #513 B1-3b fix round 1 (the coordinator's ruling 102): the aliases the held pauses'
/// fact's value `value` has an instance row of; `None` when its shape does not read: a value that
/// is no record list, a row whose `scope` is neither `instance` nor `global`, an instance row
/// without its alias as text.
pub(crate) fn pause_rows(value: &FactValue) -> Option<BTreeSet<String>> {
    let FactValue::RecordList(rows) = value else {
        return None;
    };
    let mut paused = BTreeSet::new();
    for row in rows {
        match scalar_text(row.get(PAUSE_ROW_SCOPE)).as_deref() {
            Some("instance") => {
                paused.insert(scalar_text(row.get(PAUSE_ROW_ALIAS))?);
            }
            Some("global") => {}
            _ => return None,
        }
    }
    Some(paused)
}

/// FACT-PREFIX (`runtime-client` 27): the keys [`config_seen`] reads, as the prefixes of one read
/// of the Runtime's facts: the parameters' sources, what the start found, the configuration file
/// in use, the run-time instructions, the held pauses and each bound handset's link. A record of
/// any other key is passed over there, so a read of these alone answers what the whole one did.
pub(crate) const CONFIG_FACT_PREFIXES: [&str; 6] = [
    CONFIG_PARAMETERS_FACT_PREFIX,
    CONFIG_START_FACT_KEY,
    CONFIG_SELECTION_FACT_KEY,
    CONFIG_OVERRIDES_FACT_KEY,
    SCHEDULING_PAUSE_FACT_KEY,
    DEVICE_LINK_FACT_KEY,
];

/// Workflow #513 B1-H2 fix round 1 (the coordinator's ruling 64 of 12-05): what the records of a
/// runtime fact snapshot say of the configuration ([`ConfigSeen`]), with nothing else read: each
/// record of a key it knows read as above, every other one passed over. A row of
/// `host.config_overrides` that cannot be written as JSON is the failure.
pub(crate) fn config_seen(records: &[RuntimeFactRecord]) -> Result<ConfigSeen, Outcome> {
    let mut seen = ConfigSeen::default();
    for record in records {
        // Workflow #513 B1-H2: a bound handset's link, by its instance id.
        if record.key == DEVICE_LINK_FACT_KEY
            && let RuntimeFactScope::Instance { instance_id } = &record.scope
            && let FactValue::String(state) = &record.value
            && let Ok(Value::String(id)) = serde_json::to_value(instance_id)
        {
            seen.links.insert(id, state.clone());
            continue;
        }
        // Workflow #513 B1-3b fix round 1 (ruling 102): the held pauses, read whole or not at all.
        if record.key == SCHEDULING_PAUSE_FACT_KEY {
            seen.paused = pause_rows(&record.value);
            continue;
        }
        let FactValue::RecordList(rows) = &record.value else {
            continue;
        };
        if record.key == CONFIG_OVERRIDES_FACT_KEY {
            for row in rows {
                if let (Some(key), Some(value)) = (
                    scalar_text(row.get("config_key")),
                    scalar_text(row.get("value_json")),
                ) {
                    seen.instructions.push((key, value));
                }
                // Workflow #479 INST-H fix round 1: the row whole, as a start restores it.
                seen.instruction_rows.push(
                    serde_json::to_value(row)
                        .map_err(|error| super::files::json_failure(&error))?,
                );
            }
        } else if record.key.starts_with(CONFIG_PARAMETERS_FACT_PREFIX) {
            for row in rows {
                if let (Some(key), Some(source)) =
                    (scalar_text(row.get("key")), scalar_text(row.get("source")))
                {
                    // External runners E3: the section's own row, its value the file's JSON text.
                    if key == EXTERNAL_RUNNERS {
                        seen.external_runners = scalar_text(row.get("value"))
                            .and_then(|value| serde_json::from_str(&value).ok());
                    }
                    seen.sources.insert(key, source);
                }
            }
        } else if record.key == CONFIG_START_FACT_KEY
            && let Some(row) = rows.first()
        {
            seen.start = Some(start_row(row));
        } else if record.key == CONFIG_SELECTION_FACT_KEY
            && let Some(row) = rows.first()
        {
            // Workflow #513 B1-2: the file the Runtime uses.
            seen.selection = scalar_text(row.get("config_sha256"));
        }
    }
    seen.instructions.sort();
    Ok(seen)
}

/// Workflow #513 B1-2 (`contracts/runtime-interface.md`, "Changing one instance while the Runtime
/// runs"): why an `ApplyInstanceChange` gave no change.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChangeFailed {
    /// The Runtime refused it (a Denied receipt: `instance_change_refused` with its
    /// `instance_change_problem`, or another refusal at its door): it wrote nothing. The Runtime's
    /// outcome.
    Refused(Outcome),
    /// Fix round 1 (the coordinator's rulings 34 and 38): a dry run the Runtime does not know (the
    /// client's `runtime_operation_unsupported`: the connection dropped before the receipt and the
    /// same owner answers again), a Runtime older than the request. The client's outcome.
    Unsupported(Outcome),
    /// No answer settles it (the connection or the receipt failed, the Runtime stopped, an answer
    /// that does not hold together; fix round 1: an apply's dropped connection too): the effect of
    /// an apply is not known. The client's outcome.
    Unknown(Outcome),
}

impl ChangeFailed {
    /// Workflow #513 B1-2 fix round 1 (the coordinator's ruling 38): how an `ApplyInstanceChange`
    /// (a dry run when `dry_run`) that gave no change is taken, from whether its receipt was Denied
    /// (`denied`) and the failure's outcome: Denied is [`Self::Refused`]; the client's
    /// `runtime_operation_unsupported` is [`Self::Unsupported`] for a dry run and, for an apply,
    /// [`Self::Unknown`] (a Runtime that serves the request may have dropped the connection while
    /// it applied); every other failure is [`Self::Unknown`].
    pub(crate) fn of(denied: bool, outcome: Outcome, dry_run: bool) -> Self {
        if denied {
            Self::Refused(outcome)
        } else if dry_run && outcome.is(ClientCode::RuntimeOperationUnsupported) {
            Self::Unsupported(outcome)
        } else {
            Self::Unknown(outcome)
        }
    }
}

/// Workflow #513 B1-2 fix round 1 (ruling 38): the client's failure `error` of an
/// `ApplyInstanceChange`, taken by [`ChangeFailed::of`].
fn change_failed(error: &RuntimeClientError, dry_run: bool) -> ChangeFailed {
    let denied = error
        .received_receipt()
        .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied);
    ChangeFailed::of(denied, error.outcome(), dry_run)
}

/// External runners E2: the most pages of runs ([`MAX_QUERY_RUNS_ROWS`] each, newest first) one
/// read of the runners' newest runs asks: five hundred runs, so that a person's list never reads a
/// week of a busy Runtime's runs.
const EXTERNAL_RUN_PAGES: usize = 5;

/// External runners E2: one run an external runner took part in, as the run listing gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ExternalRunSeen {
    pub(crate) request_id: RequestId,
    pub(crate) instance_id: Option<InstanceId>,
    /// How the program reached the device in that run.
    pub(crate) device_access: ExternalDeviceAccess,
    pub(crate) state: ContainedRunState,
    /// When the run recorded its first fact, and its terminal once it has one.
    pub(crate) first_fact_unix_ms: u64,
    pub(crate) terminal_unix_ms: Option<u64>,
    /// The code of the terminal's outcome, for a run that failed.
    pub(crate) failure_code: Option<CodeStr>,
}

/// External runners L1: whose newest run is asked for: a run that carries the tag of `kind`, what a
/// package names a runner by, on the application of `instance_id`; on any application when there is
/// none, for a runner attached to no application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunsOf {
    pub(crate) kind: String,
    pub(crate) instance_id: Option<InstanceId>,
}

/// External runners E2: the newest run of each runner asked about, read from the runs that began
/// from `since_unix_ms` on, newest first and at most [`EXTERNAL_RUN_PAGES`] pages of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ExternalRunsSeen {
    pub(crate) since_unix_ms: u64,
    /// How many runs were examined.
    pub(crate) examined: usize,
    /// Whether nothing newer can be missing: every runner's newest run was found, or every run of
    /// the window was examined. `false`: a runner without a run here may have one before the runs
    /// examined.
    pub(crate) complete: bool,
    /// By runner, its newest run; a runner none was found of is not here.
    pub(crate) latest: BTreeMap<String, ExternalRunSeen>,
}

impl ExternalRunsSeen {
    /// Examines `rows`, the runs after those examined, newest first: the first row that carries the
    /// tag of a runner's kind and (External runners L1) ran on that runner's application is that
    /// runner's newest run. Whether every one of `runners`, by identifier, has its own now.
    pub(crate) fn examine(
        &mut self,
        runners: &BTreeMap<String, RunsOf>,
        rows: &[QueryRunsRow],
    ) -> bool {
        for row in rows {
            self.examined += 1;
            for tag in &row.status.external {
                let its_own = runners.iter().filter(|(_, of)| {
                    of.kind == tag.runner
                        && of
                            .instance_id
                            .is_none_or(|own| row.status.instance_id == Some(own))
                });
                for (runner, _) in its_own {
                    self.latest
                        .entry(runner.clone())
                        .or_insert_with(|| ExternalRunSeen {
                            request_id: row.status.request_id,
                            instance_id: row.status.instance_id,
                            device_access: tag.device_access,
                            state: row.status.state,
                            first_fact_unix_ms: row.first_fact_unix_ms,
                            terminal_unix_ms: row.terminal_unix_ms,
                            failure_code: row
                                .status
                                .terminal
                                .as_ref()
                                .and_then(|terminal| terminal.failure_code.clone()),
                        });
                }
            }
        }
        self.latest.len() == runners.len()
    }
}

/// One instance of the latest policy evaluation: its earliest wake, its selected decision and
/// the due tasks that did not run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PlanRow {
    pub(crate) alias: String,
    pub(crate) next_wake_unix_ms: Option<u64>,
    pub(crate) selected: Option<Value>,
    pub(crate) due_tasks: Vec<String>,
}

/// The latest policy evaluation's plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct PlanSeen {
    pub(crate) evaluated_at_unix_ms: Option<u64>,
    pub(crate) instances: Vec<PlanRow>,
}

impl PlanSeen {
    pub(crate) fn row(&self, alias: &str) -> Option<&PlanRow> {
        self.instances.iter().find(|row| row.alias == alias)
    }
}

/// What an instance resume did (Workflow #453 S3; `contracts/scheduling-pause.md`, "Pauses held at
/// a first start"): the pause lifted, or the instance held again by the Runtime with
/// `instance.added` at the new pause's `revision`, which a Runtime with Workflow #453 S2 answers
/// for an entry that declares `start_paused` and that its start left unapplied (the answer
/// `SchedulingResumed` whose self-check's `failure_code` is the instance's control gate,
/// `dispatch_paused_instance`). Workflow #513 hot slice 4: a lifted one with the self-check of its
/// reconnect, when the answer has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Resumed {
    Lifted(Option<SchedulingResumeSelfCheck>),
    HeldAgain { revision: u64 },
}

/// INSTALL-BUSY (the coordinator's HR2 of 12-14): why a resume, an instance's or the global one,
/// lifted nothing, told apart as a recording's pause is (the Lab's `failed_pause`), by whether the
/// Runtime's receipt of it came back. A release names the two apart: only a resume no Runtime
/// answered is `runtime_not_running`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResumeFailed {
    /// A Runtime answered and refused it (its receipt Denied or Failed: `lease_queue_expired` when
    /// the reconnect's turn in the device's queue did not come within the Runtime's own wait, or
    /// another refusal): the Runtime's outcome. The pause stays.
    Refused(Outcome),
    /// No receipt of the Runtime's came back (no connection, the wait for the receipt ended, a
    /// receipt that did not match the request): the client's own outcome.
    Unanswered(Outcome),
}

impl ResumeFailed {
    /// The failure `error` of a resume, by the receipt it carries.
    fn of(error: &actingcommand_runtime_client::RuntimeClientError) -> Self {
        match actingcommand_lab_ops::scheduling::failed_pause(error) {
            actingcommand_lab_ops::scheduling::FailedPause::Unanswered => {
                Self::Unanswered(error.outcome())
            }
            actingcommand_lab_ops::scheduling::FailedPause::Refused
            | actingcommand_lab_ops::scheduling::FailedPause::Failed => {
                Self::Refused(error.outcome())
            }
        }
    }

    /// The failure's outcome, whichever it is.
    pub(crate) fn into_outcome(self) -> Outcome {
        match self {
            Self::Refused(outcome) | Self::Unanswered(outcome) => outcome,
        }
    }
}

/// Workflow #453 S3: an instance resume's answer as [`Resumed`] reads it.
fn resumed_of(answered: &RuntimeResult) -> Resumed {
    match answered {
        RuntimeResult::SchedulingResumed {
            revision,
            selfcheck: Some(selfcheck),
            ..
        } if selfcheck.failure_code.as_deref()
            == Some(ControlGateCode::DispatchPausedInstance.as_str()) =>
        {
            Resumed::HeldAgain {
                revision: *revision,
            }
        }
        RuntimeResult::SchedulingResumed { selfcheck, .. } => Resumed::Lifted(selfcheck.clone()),
        _ => Resumed::Lifted(None),
    }
}

/// The runs an instance pause drained: `finished` ended on their own, `cancelled` were asked to
/// stop at their next checkpoint after the drain timeout (HOLD-WAIT: never by the hold's
/// `quiet_or_lift` pause, so 0 from a Runtime that has it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Drained {
    pub(crate) finished: u32,
    pub(crate) cancelled: u32,
}

/// Ownership comes from the connection that asked and the pause it was answered, not
/// from a later status, where the same reason can already name somebody else's pause.
pub(crate) struct PauseReceipt {
    pub(crate) owner_epoch: String,
    pub(crate) revision: u64,
    pub(crate) drained: Drained,
}

/// A formal close that completed: what its wait observed, and the terminal outcome of the
/// closed start's log with the log, when one was found, with whether it is a stop (its category
/// `info` or `success`, as the watchdog judges a terminal outcome by its category alone).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Closed {
    pub(crate) wait: Value,
    pub(crate) terminal: Option<(String, String)>,
    pub(crate) stopped: bool,
}

/// Only the matching terminal and its disposition leave this connection. Neither the
/// request (which contains the phone's key) nor the whole receipt belongs in a journal.
pub(crate) struct BindingDelivery {
    pub(crate) terminal: TerminalEvent,
    pub(crate) rejected: Option<Outcome>,
}

/// One installed Runtime connection. Preparing fixes both ids without sending; only the
/// original session can consume that request. Recovery never prepares a replacement. The owner
/// [`Self::terminal`] is asked with is the one this session reads from.
pub(crate) trait BindingSession {
    fn group_snapshot(&self) -> Result<BindingSnapshot, Outcome>;
    fn group_stage(
        &self,
        writer: &BindingWriter,
        ask: &devices::GroupBinding<'_>,
        ms: u64,
    ) -> Result<devices::PreparedGroupBinding, Outcome>;
    fn group_dry_run(
        &self,
        config_sha256: &str,
        expected: HandsetGroupBindingExpectation,
    ) -> Result<(), Outcome>;
    fn group_prepare(
        &mut self,
        config_sha256: &str,
        expected: HandsetGroupBindingExpectation,
    ) -> Result<(RequestId, CorrelationId), Outcome>;
    fn snapshot(&self) -> Result<BindingSnapshot, Outcome>;
    fn stage(
        &self,
        writer: &BindingWriter,
        alias: &str,
        ticket: &str,
        target: &HandsetBindingTarget,
        ms: u64,
    ) -> Result<PreparedBinding, Outcome>;
    fn dry_run(
        &self,
        config_sha256: &str,
        expected: HandsetBindingExpectation,
    ) -> Result<(), Outcome>;
    fn prepare(
        &mut self,
        config_sha256: &str,
        expected: HandsetBindingExpectation,
    ) -> Result<(RequestId, CorrelationId), Outcome>;
    fn submit(&mut self) -> Result<BindingDelivery, Outcome>;
    fn terminal(
        &self,
        owner: OwnerEpoch,
        request: RequestId,
        correlation: CorrelationId,
        instance: InstanceId,
    ) -> Result<Option<HandsetBindingTerminal>, Outcome>;
}

struct LiveBindingSession {
    client: RuntimeClient,
    root: PathBuf,
    state: PathBuf,
    prepared: Option<PreparedHandsetBinding>,
    group_result: Option<RuntimeResult>,
}

impl BindingSession for LiveBindingSession {
    fn group_snapshot(&self) -> Result<BindingSnapshot, Outcome> {
        devices::group_binding_snapshot(&self.root, &self.state, &self.client)
    }

    fn group_stage(
        &self,
        writer: &BindingWriter,
        ask: &devices::GroupBinding<'_>,
        ms: u64,
    ) -> Result<devices::PreparedGroupBinding, Outcome> {
        devices::prepare_group_binding(writer, &self.root, &self.client, ask, ms)
    }

    fn group_dry_run(
        &self,
        config_sha256: &str,
        expected: HandsetGroupBindingExpectation,
    ) -> Result<(), Outcome> {
        if !expected.is_well_formed(true) {
            return Err(Outcome::new(ClientCode::RuntimeResultUnexpected));
        }
        let result = expected.applied(config_sha256);
        let prepared = self
            .client
            .prepare_handset_group_binding(config_sha256, expected)
            .map_err(|error| error.outcome())?;
        let receipt = self
            .client
            .submit_handset_binding(prepared)
            .map_err(|error| error.outcome())?;
        if receipt.result() != Some(&result) {
            return Err(Outcome::new(ClientCode::RuntimeResultUnexpected));
        }
        Ok(())
    }

    fn group_prepare(
        &mut self,
        config_sha256: &str,
        expected: HandsetGroupBindingExpectation,
    ) -> Result<(RequestId, CorrelationId), Outcome> {
        if !expected.is_well_formed(false) || self.prepared.is_some() {
            return Err(Outcome::new(ClientCode::RuntimeResultUnexpected));
        }
        let result = expected.applied(config_sha256);
        let prepared = self
            .client
            .prepare_handset_group_binding(config_sha256, expected)
            .map_err(|error| error.outcome())?;
        let ids = (prepared.request_id(), prepared.correlation_id());
        self.prepared = Some(prepared);
        self.group_result = Some(result);
        Ok(ids)
    }

    fn snapshot(&self) -> Result<BindingSnapshot, Outcome> {
        devices::binding_snapshot(&self.root, &self.state, &self.client)
    }

    fn stage(
        &self,
        writer: &BindingWriter,
        alias: &str,
        ticket: &str,
        target: &HandsetBindingTarget,
        ms: u64,
    ) -> Result<PreparedBinding, Outcome> {
        devices::prepare_binding(writer, &self.root, &self.client, alias, ticket, target, ms)
    }

    fn dry_run(
        &self,
        config_sha256: &str,
        expected: HandsetBindingExpectation,
    ) -> Result<(), Outcome> {
        if expected.stage_ms.is_none() {
            return Err(Outcome::new(ClientCode::RuntimeResultUnexpected));
        }
        let prepared = self
            .client
            .prepare_handset_binding(config_sha256, expected)
            .map_err(|error| error.outcome())?;
        self.client
            .submit_handset_binding(prepared)
            .map(|_| ())
            .map_err(|error| error.outcome())
    }

    fn prepare(
        &mut self,
        config_sha256: &str,
        expected: HandsetBindingExpectation,
    ) -> Result<(RequestId, CorrelationId), Outcome> {
        if expected.stage_ms.is_some() || self.prepared.is_some() {
            return Err(Outcome::new(ClientCode::RuntimeResultUnexpected));
        }
        let prepared = self
            .client
            .prepare_handset_binding(config_sha256, expected)
            .map_err(|error| error.outcome())?;
        let ids = (prepared.request_id(), prepared.correlation_id());
        self.prepared = Some(prepared);
        Ok(ids)
    }

    fn submit(&mut self) -> Result<BindingDelivery, Outcome> {
        let prepared = self
            .prepared
            .take()
            .ok_or_else(|| Outcome::new(ClientCode::RuntimeResultUnexpected))?;
        let ids = (prepared.request_id(), prepared.correlation_id());
        let group_result = self.group_result.take();
        match self.client.submit_handset_binding(prepared) {
            Ok(receipt)
                if receipt.state() == RuntimeReceiptState::Completed
                    && group_result
                        .as_ref()
                        .is_none_or(|expected| receipt.result() == Some(expected))
                    && (receipt.request_id(), receipt.correlation_id()) == ids =>
            {
                let terminal = receipt
                    .terminal()
                    .ok_or_else(|| Outcome::new(ClientCode::RuntimeResultUnexpected))?;
                Ok(BindingDelivery {
                    terminal,
                    rejected: None,
                })
            }
            Ok(_) => Err(Outcome::new(ClientCode::RuntimeResultUnexpected)),
            Err(error) => {
                let terminal = error
                    .received_receipt()
                    .filter(|receipt| {
                        matches!(
                            receipt.state(),
                            RuntimeReceiptState::Denied | RuntimeReceiptState::Failed
                        ) && (receipt.request_id(), receipt.correlation_id()) == ids
                    })
                    .and_then(|receipt| receipt.terminal());
                match terminal {
                    Some(terminal) => Ok(BindingDelivery {
                        terminal,
                        rejected: Some(error.outcome()),
                    }),
                    None => Err(error.outcome()),
                }
            }
        }
    }

    fn terminal(
        &self,
        owner: OwnerEpoch,
        request: RequestId,
        correlation: CorrelationId,
        instance: InstanceId,
    ) -> Result<Option<HandsetBindingTerminal>, Outcome> {
        self.client
            .handset_binding_terminal(owner, request, correlation, instance)
            .map_err(|error| error.outcome())
    }
}

/// What the root's Runtime is asked. Every method answers for the Runtime of `state_root`; a
/// failure is the client's or the watchdog's own outcome.
pub(crate) trait RuntimeLink {
    fn hot_view(&self, root: &Path, state_root: &Path) -> Result<View, Outcome>;
    fn hot_write(
        &self,
        state_root: &Path,
        owner: &Owner,
        write: InstallInstanceWrite<'_>,
        record: &mut dyn FnMut(RequestId, CorrelationId) -> Result<(), Outcome>,
    ) -> Result<Reply, Outcome>;
    /// The terminal the ledger holds of an apply [`Self::hot_write`] sent, by its two ids, read from
    /// the Runtime that answers now, whether or not it is the one the apply went to; `None` when it
    /// holds none, or not exactly one.
    fn hot_terminal(
        &self,
        state_root: &Path,
        request: RequestId,
        correlation: CorrelationId,
    ) -> Result<Option<HandsetBindingTerminal>, Outcome>;
    fn binding_session(
        &self,
        root: &Path,
        state_root: &Path,
    ) -> Result<Box<dyn BindingSession>, Outcome>;
    /// The answering Runtime; `None` when no Runtime holds the state root's owner lock.
    fn status(&self, state_root: &Path) -> Result<Option<RuntimeSeen>, Outcome>;
    /// The configuration facts. FACT-PREFIX (`runtime-client` 27): only the records
    /// [`config_seen`] reads ([`CONFIG_FACT_PREFIXES`]), read the one way the Runtime of the
    /// install root `root` allows (`actingcommand_lab_ops::runtime_facts::by_prefixes`): kept by a
    /// Runtime whose manifest declares it, so that a store whose whole image is over one frame
    /// still answers; read whole otherwise, its refusal answered as it is.
    fn config(&self, state_root: &Path, root: &Path) -> Result<ConfigSeen, Outcome>;
    /// The latest policy evaluation's plan, with its due tasks.
    fn plan(&self, state_root: &Path) -> Result<PlanSeen, Outcome>;
    /// Pauses the instance `alias` with `reason`, its in-flight runs waited for within
    /// `drain_timeout_ms` and the Runtime's grace (HOLD-WAIT: never asked to stop; a run still in
    /// flight then fails the pause, which the Runtime lifts). The client waits for the receipt the
    /// drain, the grace and its IO timeout, with no shorter bound. #480 PG-2c fix round 2: a pause
    /// answered before its instance was quiet is told apart ([`PauseFailed::Stands`]).
    fn pause(
        &self,
        state_root: &Path,
        alias: &str,
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Result<Drained, PauseFailed> {
        self.pause_receipt(state_root, alias, reason, drain_timeout_ms)
            .map(|receipt| receipt.drained)
    }
    /// The same request with the identity needed to verify a hot-only device hold.
    fn pause_receipt(
        &self,
        state_root: &Path,
        alias: &str,
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Result<PauseReceipt, PauseFailed>;
    /// INST-2 fix round 1 (review S2 M3): pauses every instance of `aliases` with `reason` at
    /// once, so no instance keeps dispatching while another drains; each answer by alias, in the
    /// order given. The default pauses one after the other (the fake Runtime overrides it to
    /// record the batch); the machine's Runtime pauses them in parallel.
    fn pause_many(
        &self,
        state_root: &Path,
        aliases: &[String],
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Vec<(String, Result<Drained, PauseFailed>)> {
        aliases
            .iter()
            .map(|alias| {
                (
                    alias.clone(),
                    self.pause(state_root, alias, reason, drain_timeout_ms),
                )
            })
            .collect()
    }
    /// Lifts exactly the pause of `alias` the caller saw: in `owner_epoch` at `revision`; what the
    /// Runtime did (Workflow #453 S3: it may hold the instance again, [`Resumed`]). INSTALL-BUSY: a
    /// failure says whether a Runtime answered it ([`ResumeFailed`]).
    fn resume(
        &self,
        state_root: &Path,
        alias: &str,
        owner_epoch: &str,
        revision: u64,
    ) -> Result<Resumed, ResumeFailed>;
    /// Workflow #421 INST-5b: sets the global pause with `reason` (`drain_timeout_ms` is checked
    /// as for every pause; a global pause drains nothing); the revision it answers.
    fn pause_global(
        &self,
        state_root: &Path,
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Result<u64, Outcome>;
    /// Workflow #421 INST-5b: lifts exactly the global pause the caller saw: in `owner_epoch` at
    /// `revision`. INSTALL-BUSY: a failure as [`Self::resume`]'s.
    fn resume_global(
        &self,
        state_root: &Path,
        owner_epoch: &str,
        revision: u64,
    ) -> Result<(), ResumeFailed>;
    /// The formal close (`request-shutdown`), asked once, then the wait until the owner record
    /// closed and the process exited, at most `wait_ms`; nothing is killed. The terminal outcome
    /// is read from the logs of `root`. A refused request is the Runtime's refusal as its receipt's
    /// outcome; Workflow #503 SD-1: one that carries `retry_after_ms` (`runtime_shutdown_settling`)
    /// is asked again by the close step ([`super::hold::run_close`]), never here, each ask with
    /// the whole `wait_ms` for the stop after it.
    fn shutdown(&self, root: &Path, state_root: &Path, wait_ms: u64) -> Result<Closed, Outcome>;
    /// The Runtime's report of its own start; `None` from a build that does not know the read.
    fn start_report(&self, state_root: &Path) -> Result<Option<Value>, Outcome>;
    /// The watchdog's manual start of `target`, its output in `log` (created here).
    fn spawn(&self, target: &Target<'_>, log: &Path) -> Result<Box<dyn StartedProcess>, Outcome>;
    /// The readiness probe: the owner that holds the owner lock of `state_root` and answers.
    fn answering_owner(&self, state_root: &Path) -> Option<LiveOwner>;
    /// Workflow #434 LAB-3: the catalog the Runtime's latest evaluation ran under
    /// (`ScheduleExplanation`'s `catalog_hash`); `None` before its first evaluated cycle. The
    /// rescue module's `place` waits for a new composition by it.
    fn catalog_hash(&self, state_root: &Path) -> Result<Option<String>, Outcome>;
    /// Workflow #513 B1-2: `ApplyInstanceChange` (`runtime-client` 21): with `dry_run` the
    /// candidate `part` (a file name beside the configuration file) whose hash is `config_sha256`
    /// (`sha256:<hex>`), judged and nothing changed; without it the configuration file itself,
    /// applied. The change the Runtime answered, or why it gave none ([`ChangeFailed`]).
    fn apply_instance_change(
        &self,
        state_root: &Path,
        config_sha256: &str,
        part: Option<&str>,
        dry_run: bool,
    ) -> Result<InstanceChange, ChangeFailed>;
    /// External runners E4 (`runtime-client` 40): the apply of [`Self::apply_instance_change`] that
    /// also asks for the tasks a pause still holds over a runner it registers
    /// (`InstanceChange::paused_tasks`).
    fn apply_runner_change(
        &self,
        state_root: &Path,
        config_sha256: &str,
    ) -> Result<InstanceChange, ChangeFailed>;
    /// Since 0.12.200 (`runtime-client` 46): the apply of [`Self::apply_instance_change`] that also asks
    /// for the device the instance had and the one it has now (`InstanceChange::device`).
    fn apply_instance_change_with_device(
        &self,
        state_root: &Path,
        config_sha256: &str,
    ) -> Result<InstanceChange, ChangeFailed>;
    /// External runners E2: the newest run of each of `runners`, by identifier, among the runs that
    /// began from `since_unix_ms` on (`QueryRuns`, `runtime-client` 32; [`ExternalRunsSeen`]).
    fn external_runs(
        &self,
        state_root: &Path,
        runners: &BTreeMap<String, RunsOf>,
        since_unix_ms: u64,
    ) -> Result<ExternalRunsSeen, Outcome>;
}

/// The machine's Runtime. Workflow #434 LAB-6S2-B1: every connection it makes declares the word
/// of the program that runs the command (`crate::runtime_start::client_config`): the rescue
/// module's, or `actingctl install`'s (`Lab-CLI` since LAB-6S2-B2; none before, as on 0.12.58).
pub(crate) struct SystemRuntime {
    initiator: Option<Initiator>,
}

impl SystemRuntime {
    /// The machine's Runtime, reached with the word `initiator`.
    pub(crate) const fn of(initiator: Option<Initiator>) -> Self {
        Self { initiator }
    }

    /// The word its connections declare.
    pub(crate) const fn initiator(&self) -> Option<Initiator> {
        self.initiator
    }
}

fn connect(state_root: &Path, initiator: Option<Initiator>) -> Result<RuntimeClient, Outcome> {
    RuntimeClient::connect(crate::runtime_start::client_config(state_root, initiator))
        .map_err(|error| error.outcome())
}

/// An owner epoch's text, as runtime-info and the status spell it.
pub(super) fn epoch_text(epoch: OwnerEpoch) -> String {
    match serde_json::to_value(epoch) {
        Ok(Value::String(text)) => text,
        _ => String::new(),
    }
}

fn scalar_text(value: Option<&FactScalar>) -> Option<String> {
    match value {
        Some(FactScalar::String(text)) => Some(text.clone()),
        _ => None,
    }
}

/// Workflow #454 (register §1.348): the `config.start` fact's row as the installer's predicate
/// reads it (`postcheck::first_epoch_of`): its text members as strings, its boolean members as
/// booleans; a member of another type is left out, so it reads as absent.
fn start_row(row: &BTreeMap<String, FactScalar>) -> Value {
    let mut members = serde_json::Map::new();
    for (member, scalar) in row {
        let value = match scalar {
            FactScalar::String(text) => Value::String(text.clone()),
            FactScalar::Boolean(flag) => Value::Bool(*flag),
            _ => continue,
        };
        members.insert(member.clone(), value);
    }
    Value::Object(members)
}

/// Lifts exactly the pause of `scope` the caller saw: in `owner_epoch` at `revision`, on a
/// connection that declares `initiator`; the Runtime's answer. INSTALL-BUSY: a failure says whether
/// a Runtime answered ([`ResumeFailed::of`]); an epoch that does not read, and a connection not
/// made, sent nothing, so no Runtime answered.
fn resume_seen(
    state_root: &Path,
    initiator: Option<Initiator>,
    scope: SchedulingPauseScope,
    owner_epoch: &str,
    revision: u64,
) -> Result<RuntimeResult, ResumeFailed> {
    let owner_epoch =
        serde_json::from_value::<OwnerEpoch>(Value::String(owner_epoch.to_owned()))
            .map_err(|error| ResumeFailed::Unanswered(super::files::json_failure(&error)))?;
    let client = connect(state_root, initiator).map_err(ResumeFailed::Unanswered)?;
    client
        .resume_scheduling_expected(
            scope,
            SchedulingPauseExpectation {
                owner_epoch,
                revision,
            },
        )
        .map_err(|error| ResumeFailed::of(&error))
}

/// The owner journal is unreadable while locked. Only the current connection
/// can attest to the owner; never substitute an unlocked historical record.
fn instance_client(
    state_root: &Path,
    initiator: Option<Initiator>,
) -> Result<(RuntimeClient, Owner, RuntimeControlPlaneStatus), Outcome> {
    let unavailable = || {
        super::refusal(
            crate::codes::InstallLocation::ConfigReplace,
            crate::codes::InstallRefusal::RuntimeNotRunning,
        )
        .path(state_root)
    };
    match observe::owner_journal(state_root)? {
        (OwnerLock::Locked, OwnerJournal::Absent) => {}
        (_, OwnerJournal::Unrecognised { failure }) => return Err(unavailable().caused_by(failure)),
        _ => return Err(unavailable()),
    }
    let client = connect(state_root, initiator)?;
    if client
        .channel_unsupported()
        .map_err(|error| error.outcome())?
    {
        return Err(unavailable());
    }
    let status = client.status().map_err(|error| error.outcome())?;
    let info = client.runtime_info();
    let current = observe::runtime_info(state_root).ok_or_else(unavailable)?;
    if observe::owner_journal(state_root)?.0 != OwnerLock::Locked
        || status.owner_epoch() != info.owner_epoch()
        || current["owner_epoch"] != json!(info.owner_epoch())
        || current["pid"] != info.pid()
        || current["started_at_unix_ms"] != info.started_at_unix_ms()
    {
        return Err(unavailable());
    }
    let owner = Owner {
        epoch: epoch_text(info.owner_epoch()),
        pid: info.pid(),
        started: info.started_at_unix_ms(),
    };
    Ok((client, owner, status))
}

fn unexpected() -> Outcome {
    Outcome::new(ClientCode::RuntimeResultUnexpected)
}

impl RuntimeLink for SystemRuntime {
    fn hot_view(&self, root: &Path, state_root: &Path) -> Result<View, Outcome> {
        let (client, owner, status) = instance_client(state_root, self.initiator)?;
        let read =
            actingcommand_lab_ops::runtime_facts::read(&client, &CONFIG_FACT_PREFIXES, Some(root))
                .map_err(|error| error.outcome())?;
        let records = &read.snapshot.records;
        let observed = |key: &str| -> Result<Option<u64>, Outcome> {
            let mut found = records.iter().filter(|record| record.key == key);
            let Some(record) = found.next() else {
                return Ok(None);
            };
            if found.next().is_some()
                || record.scope != RuntimeFactScope::Runtime
                || record.source != actingcommand_contract::OriginModule::Runtime
                || record.ttl_ms.is_some()
                || !matches!(&record.value,FactValue::RecordList(rows) if key != CONFIG_SELECTION_FACT_KEY || rows.len()==1)
            {
                return Err(unexpected());
            }
            Ok(Some(record.observed_at_unix_ms))
        };
        let config = config_seen(records)?;
        let mut instances = BTreeMap::new();
        for row in status.instances() {
            let id = serde_json::to_value(row.instance_id())
                .map_err(|error| super::files::json_failure(&error))?;
            let member = Member {
                id: id.as_str().ok_or_else(unexpected)?.to_owned(),
                pause: row.pause().map(|pause| Pause {
                    reason: pause.pause_reason.clone(),
                    revision: pause.revision,
                    deadline: pause.expires_at_unix_ms,
                    released: pause.stage == InstancePauseStage::Released,
                }),
            };
            if instances
                .insert(row.instance_alias().to_owned(), member)
                .is_some()
            {
                return Err(unexpected());
            }
        }
        Ok(View {
            owner,
            instances,
            global: status.scheduling_pause().map(|pause| Pause {
                reason: pause.pause_reason.clone(),
                revision: pause.revision,
                deadline: None,
                released: false,
            }),
            pause_rows: config.paused,
            selection: config.selection.ok_or_else(unexpected)?,
            selected_at: observed(CONFIG_SELECTION_FACT_KEY)?.ok_or_else(unexpected)?,
            version: read.config_version.ok_or_else(unexpected)?,
            overrides_at: observed(CONFIG_OVERRIDES_FACT_KEY)?,
            instructions: config.instruction_rows,
        })
    }

    fn hot_write(
        &self,
        state_root: &Path,
        owner: &Owner,
        write: InstallInstanceWrite<'_>,
        record: &mut dyn FnMut(RequestId, CorrelationId) -> Result<(), Outcome>,
    ) -> Result<Reply, Outcome> {
        let (client, current, _) = instance_client(state_root, self.initiator)?;
        if &current != owner {
            return Err(unexpected());
        }
        let receipt = client.install_instance_once(write, record)?;
        if receipt.state() == RuntimeReceiptState::Denied {
            return Ok(Reply::Denied {
                terminal: receipt.terminal(),
                cause: receipt.outcome().envelope(Detail::Full),
            });
        }
        if receipt.state() != RuntimeReceiptState::Completed {
            return Err(unexpected());
        }
        match (write, receipt.result()) {
            (
                InstallInstanceWrite::Apply { .. },
                Some(RuntimeResult::InstanceChangeApplied { change }),
            ) if receipt
                .outcome()
                .is(ReceiptCode::ApplyInstanceChangeCompleted) =>
            {
                Ok(Reply::Applied {
                    terminal: receipt.terminal().ok_or_else(unexpected)?,
                    change: Box::new(change.clone()),
                })
            }
            (
                InstallInstanceWrite::Pause { alias, .. },
                Some(
                    result @ RuntimeResult::SchedulingPaused {
                        scope: SchedulingPauseScope::Instance { instance_alias },
                        revision,
                        drained: Some(_),
                    },
                ),
            ) if instance_alias == alias
                && receipt.outcome().is(ReceiptCode::PauseSchedulingCompleted) =>
            {
                quiet_hold(SchedulingPauseAnswer {
                    result: result.clone(),
                    outcome: receipt.outcome().clone(),
                })
                .map_err(|cause| {
                    cause.joined(
                        actingcommand_contract::outcome::CauseRelation::Related,
                        receipt.outcome().clone(),
                    )
                })?;
                Ok(Reply::Paused {
                    revision: *revision,
                })
            }
            (
                InstallInstanceWrite::Return { alias, .. },
                Some(RuntimeResult::SchedulingResumed {
                    scope: SchedulingPauseScope::Instance { instance_alias },
                    revision,
                    selfcheck,
                }),
            ) if instance_alias == alias
                && receipt.outcome().is(ReceiptCode::ResumeSchedulingCompleted) =>
            {
                Ok(Reply::Returned {
                    revision: *revision,
                    selfcheck: selfcheck.clone(),
                })
            }
            _ => Err(unexpected().caused_by(receipt.outcome().clone())),
        }
    }

    fn hot_terminal(
        &self,
        state_root: &Path,
        request: RequestId,
        correlation: CorrelationId,
    ) -> Result<Option<HandsetBindingTerminal>, Outcome> {
        let (client, _, _) = instance_client(state_root, self.initiator)?;
        client
            .instance_change_terminal(client.runtime_info().owner_epoch(), request, correlation)
            .map_err(|error| error.outcome())
    }

    fn binding_session(
        &self,
        root: &Path,
        state_root: &Path,
    ) -> Result<Box<dyn BindingSession>, Outcome> {
        let client = connect(state_root, self.initiator)?;
        Ok(Box::new(LiveBindingSession {
            client,
            root: root.to_owned(),
            state: state_root.to_owned(),
            prepared: None,
            group_result: None,
        }))
    }

    fn status(&self, state_root: &Path) -> Result<Option<RuntimeSeen>, Outcome> {
        let (lock, _) = observe::owner_journal(state_root)?;
        if lock != OwnerLock::Locked {
            return Ok(None);
        }
        let client = connect(state_root, self.initiator)?;
        let status = client.status().map_err(|error| error.outcome())?;
        let info = client.runtime_info();
        Ok(Some(RuntimeSeen {
            owner_epoch: epoch_text(status.owner_epoch()),
            pid: info.pid(),
            started_at_unix_ms: info.started_at_unix_ms(),
            global_pause: status.scheduling_pause().map(|pause| PauseSeen {
                reason: pause.pause_reason.clone(),
                revision: pause.revision,
                expires_at_unix_ms: None,
                released: false,
            }),
            instances: status
                .instances()
                .iter()
                .map(|instance| InstanceSeen {
                    alias: instance.instance_alias().to_owned(),
                    pause: instance.pause().map(|pause| PauseSeen {
                        reason: pause.pause_reason.clone(),
                        revision: pause.revision,
                        expires_at_unix_ms: pause.expires_at_unix_ms,
                        released: pause.stage == InstancePauseStage::Released,
                    }),
                    lease_active: instance.lease_active(),
                    queued_requests: instance.queued_request_count(),
                    device_withheld: instance.takeover_cooldown_active()
                        || instance.device_held().is_some(),
                    game: instance.game_id().map(str::to_owned),
                })
                .collect(),
        }))
    }

    fn catalog_hash(&self, state_root: &Path) -> Result<Option<String>, Outcome> {
        let client = connect(state_root, self.initiator)?;
        client
            .schedule_explanation(None, false)
            .map(|explanation| explanation.catalog_hash)
            .map_err(|error| error.outcome())
    }

    fn config(&self, state_root: &Path, root: &Path) -> Result<ConfigSeen, Outcome> {
        let client = connect(state_root, self.initiator)?;
        let read =
            actingcommand_lab_ops::runtime_facts::read(&client, &CONFIG_FACT_PREFIXES, Some(root))
                .map_err(|error| error.outcome())?;
        config_seen(&read.snapshot.records)
    }

    fn plan(&self, state_root: &Path) -> Result<PlanSeen, Outcome> {
        let client = connect(state_root, self.initiator)?;
        let explanation = client
            .schedule_explanation(None, true)
            .map_err(|error| error.outcome())?;
        Ok(PlanSeen {
            evaluated_at_unix_ms: explanation.evaluated_at_unix_ms,
            instances: explanation
                .instances
                .iter()
                .map(|entry| PlanRow {
                    alias: entry.instance_alias.clone(),
                    next_wake_unix_ms: entry.next_wake_unix_ms,
                    selected: entry.selected.as_ref().map(|selected| {
                        json!({
                            "task_id": selected.task_id,
                            "decision_id": selected.decision_id,
                            "dispatch_state": selected.dispatch_state,
                        })
                    }),
                    due_tasks: entry
                        .candidates
                        .iter()
                        .filter(|candidate| {
                            candidate.eligibility == ScheduleCandidateEligibility::True
                        })
                        .map(|candidate| candidate.task_id.clone())
                        .collect(),
                })
                .collect(),
        })
    }

    fn pause_many(
        &self,
        state_root: &Path,
        aliases: &[String],
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Vec<(String, Result<Drained, PauseFailed>)> {
        // One connection and one pause per instance, all at once: each gate closes at once and
        // the drains run side by side. A panic in one is the installer's own defect and is
        // raised again (loud), never turned into a result.
        std::thread::scope(|scope| {
            let pending = aliases
                .iter()
                .map(|alias| {
                    let handle = scope
                        .spawn(move || self.pause(state_root, alias, reason, drain_timeout_ms));
                    (alias.clone(), handle)
                })
                .collect::<Vec<_>>();
            pending
                .into_iter()
                .map(|(alias, handle)| match handle.join() {
                    Ok(result) => (alias, result),
                    Err(panic) => std::panic::resume_unwind(panic),
                })
                .collect()
        })
    }

    fn pause_receipt(
        &self,
        state_root: &Path,
        alias: &str,
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Result<PauseReceipt, PauseFailed> {
        let client = connect(state_root, self.initiator).map_err(PauseFailed::Failed)?;
        let answer = client
            .pause_scheduling_as(
                SchedulingPauseScope::Instance {
                    instance_alias: alias.to_owned(),
                },
                reason.clone(),
                drain_timeout_ms,
                HOLD_PAUSE_MODE,
            )
            .map_err(
                |error| match actingcommand_lab_ops::scheduling::failed_pause(&error) {
                    actingcommand_lab_ops::scheduling::FailedPause::Refused => {
                        PauseFailed::Failed(error.outcome())
                    }
                    _ => PauseFailed::Unanswered(error.outcome()),
                },
            )?;
        match quiet_hold(answer).map_err(PauseFailed::Stands)? {
            RuntimeResult::SchedulingPaused {
                revision,
                drained: Some(summary),
                ..
            } => Ok(PauseReceipt {
                owner_epoch: epoch_text(client.runtime_info().owner_epoch()),
                revision,
                drained: Drained {
                    finished: summary.finished,
                    cancelled: summary.cancelled,
                },
            }),
            _ => Err(PauseFailed::Unanswered(Outcome::new(
                ClientCode::RuntimeResultUnexpected,
            ))),
        }
    }

    fn resume(
        &self,
        state_root: &Path,
        alias: &str,
        owner_epoch: &str,
        revision: u64,
    ) -> Result<Resumed, ResumeFailed> {
        resume_seen(
            state_root,
            self.initiator,
            SchedulingPauseScope::Instance {
                instance_alias: alias.to_owned(),
            },
            owner_epoch,
            revision,
        )
        .map(|answered| resumed_of(&answered))
    }

    fn pause_global(
        &self,
        state_root: &Path,
        reason: &SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> Result<u64, Outcome> {
        let client = connect(state_root, self.initiator)?;
        let paused = quiet_hold(
            client
                .pause_scheduling_as(
                    SchedulingPauseScope::Global,
                    reason.clone(),
                    drain_timeout_ms,
                    HOLD_PAUSE_MODE,
                )
                .map_err(|error| error.outcome())?,
        )?;
        // The client answers only the `SchedulingPaused` of the scope it asked for.
        let RuntimeResult::SchedulingPaused { revision, .. } = paused else {
            return Err(Outcome::new(
                actingcommand_runtime_client::ClientCode::RuntimeResultUnexpected,
            ));
        };
        Ok(revision)
    }

    fn resume_global(
        &self,
        state_root: &Path,
        owner_epoch: &str,
        revision: u64,
    ) -> Result<(), ResumeFailed> {
        resume_seen(
            state_root,
            self.initiator,
            SchedulingPauseScope::Global,
            owner_epoch,
            revision,
        )
        .map(drop)
    }

    fn shutdown(&self, root: &Path, state_root: &Path, wait_ms: u64) -> Result<Closed, Outcome> {
        let client = connect(state_root, self.initiator)?;
        let since = client.runtime_info().started_at_unix_ms();
        client.request_shutdown().map_err(|error| error.outcome())?;
        let target = client.runtime_info().shutdown_target();
        // Close the connection so the waiting installer leaves nothing for the Runtime to drain.
        drop(client);
        let wait = actingcommand_lab_ops::shutdown_wait::wait_for_shutdown(
            state_root,
            &target,
            Duration::from_millis(wait_ms),
        )?;
        let mut directories = vec![root.to_path_buf(), root.join("watchdog")];
        directories.extend(observe::console_log_directory());
        let terminal = observe::terminal_after(&directories, since, Some(root))?;
        let stopped = terminal.as_ref().is_some_and(|terminal| {
            matches!(
                terminal.outcome.category(),
                Category::Info | Category::Success
            )
        });
        let terminal =
            terminal.map(|terminal| (terminal.outcome.code().as_str().to_owned(), terminal.log));
        Ok(Closed {
            wait,
            terminal,
            stopped,
        })
    }

    fn start_report(&self, state_root: &Path) -> Result<Option<Value>, Outcome> {
        let client = connect(state_root, self.initiator)?;
        match client.start_report() {
            Ok(report) => serde_json::to_value(report)
                .map(Some)
                .map_err(|error| super::files::json_failure(&error)),
            Err(error)
                if error
                    .outcome()
                    .is(actingcommand_runtime_client::ClientCode::RuntimeOperationUnsupported) =>
            {
                Ok(None)
            }
            Err(error) => Err(error.outcome()),
        }
    }

    fn spawn(&self, target: &Target<'_>, log: &Path) -> Result<Box<dyn StartedProcess>, Outcome> {
        start::preflight(target)?;
        let entry = target.entry();
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(log)
            .map_err(|error| {
                crate::watchdog::io_failure(
                    crate::codes::ActingctlCode::LogCreateFailed,
                    log,
                    &error,
                    IoOp::Create,
                )
            })?;
        match start::system().spawn(target, &entry, file, log, false) {
            Ok((_, started)) => Ok(started),
            Err(attempt) => Err(attempt.result.err().unwrap_or_else(|| {
                Outcome::new(crate::codes::ActingctlCode::SpawnFailed).path(&entry)
            })),
        }
    }

    fn answering_owner(&self, state_root: &Path) -> Option<LiveOwner> {
        start::system_as(self.initiator).answering_owner(state_root)
    }

    fn apply_instance_change(
        &self,
        state_root: &Path,
        config_sha256: &str,
        part: Option<&str>,
        dry_run: bool,
    ) -> Result<InstanceChange, ChangeFailed> {
        let client = connect(state_root, self.initiator).map_err(ChangeFailed::Unknown)?;
        client
            .apply_instance_change(config_sha256, part, dry_run)
            .map_err(|error| change_failed(&error, dry_run))
    }

    fn apply_runner_change(
        &self,
        state_root: &Path,
        config_sha256: &str,
    ) -> Result<InstanceChange, ChangeFailed> {
        let client = connect(state_root, self.initiator).map_err(ChangeFailed::Unknown)?;
        client
            .apply_instance_change_with_paused_tasks(config_sha256)
            .map_err(|error| change_failed(&error, false))
    }

    fn apply_instance_change_with_device(
        &self,
        state_root: &Path,
        config_sha256: &str,
    ) -> Result<InstanceChange, ChangeFailed> {
        let client = connect(state_root, self.initiator).map_err(ChangeFailed::Unknown)?;
        client
            .apply_instance_change_with_device(config_sha256)
            .map_err(|error| change_failed(&error, false))
    }

    fn external_runs(
        &self,
        state_root: &Path,
        runners: &BTreeMap<String, RunsOf>,
        since_unix_ms: u64,
    ) -> Result<ExternalRunsSeen, Outcome> {
        let client = connect(state_root, self.initiator)?;
        let mut seen = ExternalRunsSeen {
            since_unix_ms,
            ..ExternalRunsSeen::default()
        };
        let mut cursor = None;
        for _ in 0..EXTERNAL_RUN_PAGES {
            let page = client
                .query_runs(QueryRunsRequest {
                    instance_id: None,
                    since_unix_ms,
                    until_unix_ms: None,
                    cursor,
                    limit: MAX_QUERY_RUNS_ROWS,
                    states: Vec::new(),
                    dispatch: None,
                    task_prefix: None,
                    package_prefix: None,
                    with_reclaimed: false,
                })
                .map_err(|error| error.outcome())?;
            let found_every = seen.examine(runners, &page.rows);
            if found_every || page.next.is_none() {
                seen.complete =
                    found_every || page.coverage.state == QueryRunsCoverageState::Complete;
                break;
            }
            cursor = page.next;
        }
        Ok(seen)
    }
}
