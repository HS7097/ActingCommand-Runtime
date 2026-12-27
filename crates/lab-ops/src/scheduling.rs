// SPDX-License-Identifier: AGPL-3.0-only

//! The scheduling operations (Workflow #434 LAB-1b; register §1.287), moved from actingctl's
//! `main.rs` and MCP's `ac_pause` and `ac_resume`. Each sends its request on the connection it is
//! given and answers what the Runtime answered:
//!
//! - `pause` (`actingctl pause`, MCP `ac_pause`): `PauseScheduling`; without an instance the
//!   pause is global (Workflow #191 ps1);
//! - `resume` (`actingctl resume`, MCP `ac_resume`): `ResumeScheduling`; MCP lifts only the pause
//!   it read (`SchedulingPauseExpectation`);
//! - `offset` (`actingctl task-offset`): one manual priority offset through the ordinary fact
//!   publication, `PublishFacts` (Workflow #308 slice 4a-2).
//!
//! #463 S1-7 (`contracts/lab-recording.md`, "A recording holds its instance"): the hold of a
//! recording, which the Lab's `record` commands take and release through these: `record start`
//! reads the pause the instance shows ([`instance_pause_reason`]) and, when it shows none, writes
//! its session header naming its own hold and then pauses the instance's scheduling as `pause`
//! does ([`pause_for_recording`]; fix round 2: the header first, so that a start that is killed in
//! the drain leaves a header that names the pause); #480 PG-2a: a pause the Runtime refused left
//! no pause, and of a pause that failed in a stage the status tells whether one stands
//! ([`failed_pause`]). The end of the recording resumes only the pause that shows its reason,
//! found by that reason as the rescue module's `release_own` finds its own
//! ([`release_recording_hold`]), and each `--record` press or application operation reads whether
//! the instance is held ([`instance_scheduling_paused`]). PAUSE-EXPIRY fix round 1: `record start`
//! reads the shown pause whole ([`instance_pause_shown`]) and borrows it only when it has no
//! deadline; one with a deadline ends the start ([`held_until_deadline`]), nothing held. #517
//! TAKEOVER: an agent's takeover (`crate::takeover`) takes and releases its holds through the same
//! two functions, its pause with a deadline ([`pause_tool_hold`]); fix round 1: released only
//! where both its reason and its deadline are its own ([`release_hold_where`]).

use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    EventId, FactObservation, FactRecord, FactScope, InstancePauseStage, InstancePauseState,
    OwnerEpoch, PauseObstacle, RuntimeControlPlaneStatus, RuntimeReceipt, RuntimeReceiptState,
    RuntimeResult, SanitizationError, SchedulingPauseExpectation, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope,
};
use actingcommand_runtime_client::{
    RuntimeClient, RuntimeClientError, SchedulingPauseAnswer, SchedulingResumeAnswer,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// The CLI's `pause` defaults (Workflow #191 ps1): the reason code and the instance drain
/// timeout.
pub const CLI_PAUSE_REASON: &str = "operator";
pub const CLI_DRAIN_TIMEOUT_MS: u64 = 60_000;
/// MCP `ac_pause`'s reason code by default, and its drain timeout in seconds by default and at
/// most.
pub const MCP_PAUSE_REASON: &str = "mcp.pause";
pub const MCP_DRAIN_TIMEOUT_S: u64 = 60;
pub const MCP_MAX_DRAIN_TIMEOUT_S: u64 = 600;
/// The drain of the Lab's `pause` row when none is given (the operation table's `drain` default,
/// 300 s); #463 S1-7: a recording's hold waits as that pause waits.
pub const LAB_PAUSE_DRAIN_TIMEOUT_MS: u64 = 300_000;
/// `source_detector` of the priority offsets `offset` publishes.
const TASK_OFFSET_DETECTOR: &str = "actingctl.task-offset";

/// The scope of a pause or resume: the instance `instance_alias`, or every instance without one.
pub fn pause_scope(instance_alias: Option<String>) -> SchedulingPauseScope {
    match instance_alias {
        Some(instance_alias) => SchedulingPauseScope::Instance { instance_alias },
        None => SchedulingPauseScope::Global,
    }
}

// Workflow #434 LAB-6S4a (0.12.63): `scope_alias`, the instance MCP's provenance and its jobs
// named, went with the provenance before a write.

/// `pause`: scheduling paused on `scope` for `reason`, an instance's runs drained within
/// `drain_timeout_ms`; the Runtime's result. #480 PG-2c: a person's pause (`stand`), as
/// the Lab's `pause` and its MCP tool send it.
pub fn pause(
    client: &RuntimeClient,
    scope: SchedulingPauseScope,
    reason: SchedulingPauseReason,
    drain_timeout_ms: u64,
) -> Result<RuntimeResult, RuntimeClientError> {
    client.pause_scheduling(scope, reason, drain_timeout_ms)
}

/// #480 PG-2c (register §1.472; `contracts/scheduling-pause.md`, "Two modes"): the Lab's `pause`
/// row (its command line and `ac_pause`): a person's or an agent's pause, `stand` always, with the
/// receipt's outcome, whose cause says when the pause answered before its instance was quiet
/// (`scheduling_pause_standing`) or a shutdown or a resume ended its stages.
pub fn pause_standing(
    client: &RuntimeClient,
    scope: SchedulingPauseScope,
    reason: SchedulingPauseReason,
    drain_timeout_ms: u64,
) -> Result<SchedulingPauseAnswer, RuntimeClientError> {
    client.pause_scheduling_as(scope, reason, drain_timeout_ms, SchedulingPauseMode::Stand)
}

/// MCP's answer of a pause: `{paused, owner_epoch}`, the epoch `resume` expects back.
pub fn paused_answer(paused: &RuntimeResult, owner_epoch: OwnerEpoch) -> Value {
    json!({"paused": paused, "owner_epoch": owner_epoch})
}

/// `resume`: scheduling resumed on `scope`, whatever pause it holds; the Runtime's result.
pub fn resume(
    client: &RuntimeClient,
    scope: SchedulingPauseScope,
) -> Result<RuntimeResult, RuntimeClientError> {
    client.resume_scheduling(scope)
}

/// `resume` of only the pause the caller read (`expected`); the Runtime's result.
pub fn resume_expected(
    client: &RuntimeClient,
    scope: SchedulingPauseScope,
    expected: SchedulingPauseExpectation,
) -> Result<RuntimeResult, RuntimeClientError> {
    client.resume_scheduling_expected(scope, expected)
}

/// #480 PG-2d (register §1.481; `contracts/scheduling-pause.md`, "Resume"): the Lab's `resume` row
/// (its command line and `ac_resume`): [`resume`] with the receipt's outcome, whose cause says when
/// the Runtime ran no reconnect, one of two: it lifted a person's pause that was not quiet yet
/// (`scheduling_resume_without_reconnect`), or (Workflow #479 F-2) the instance's device system has
/// no backend in this build, an iOS handset (`scheduling_resume_without_backend`).
pub fn resume_as(
    client: &RuntimeClient,
    scope: SchedulingPauseScope,
) -> Result<SchedulingResumeAnswer, RuntimeClientError> {
    client.resume_scheduling_as(scope)
}

/// #480 PG-2d: [`resume_expected`] with the receipt's outcome, for the Lab's `resume` row.
pub fn resume_expected_as(
    client: &RuntimeClient,
    scope: SchedulingPauseScope,
    expected: SchedulingPauseExpectation,
) -> Result<SchedulingResumeAnswer, RuntimeClientError> {
    client.resume_scheduling_expected_as(scope, expected)
}

/// #479 PERSON fix round 1 (`runtime-client` 19; `contracts/scheduling-pause.md`, "Resume"): the
/// Lab's `resume` row given `dealt_with`, a person's word that the page the instance waits on is
/// dealt with: [`resume_as`], or with `expected` [`resume_expected_as`], whose request also ends the
/// instance's wait for a person. No tool's own release of its hold sends it.
pub fn resume_dealt_with_as(
    client: &RuntimeClient,
    scope: SchedulingPauseScope,
    expected: Option<SchedulingPauseExpectation>,
) -> Result<SchedulingResumeAnswer, RuntimeClientError> {
    client.resume_scheduling_dealt_with_as(scope, expected)
}

/// The two members of a pause the `resume` row's `expect` names it by, as the Lab's answers and
/// `SchedulingPauseExpectation` spell them.
pub const PAUSE_OWNER_EPOCH: &str = "owner_epoch";
pub const PAUSE_REVISION: &str = "revision";

/// Why a value given as `expect` names no pause ([`pause_expectation`]): one word of
/// `argument_problem` for one cause, and the member at fault when the cause is a member's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectationRefused {
    pub problem: ArgumentProblem,
    pub member: Option<&'static str>,
}

impl ExpectationRefused {
    /// The refusal of `--expect`: `actingctl_usage_invalid` with the word and the member.
    pub fn outcome(self) -> Outcome {
        let refused = cli_line::usage_invalid(Some("--expect"), self.problem);
        match self.member {
            Some(member) => refused.member(member),
            None => refused,
        }
    }
}

/// Since 0.12.186 (`contracts/scheduling-pause.md`, "Conditional resume"; the coordinator's ruling
/// of 12-25): the pause `given`, the `resume` row's `expect`, names. It is a pause as an answer of
/// the Lab shows it, handed back whole: `status`'s `instances[].pause` or `global_pause`, or the
/// answer of `pause`, each of which holds the pause's `revision` and the `owner_epoch` it counts in.
/// Only these two members are read; the others (the stage, the reason, ...) say what the caller saw
/// and are held to nothing, since the Runtime compares the pause itself. `{owner_epoch, revision}`
/// alone does as well. The command line gives the JSON its text holds; an MCP call gives the
/// object, or the JSON text of it (the tool's schema types no JSON value, so a client may send
/// either).
///
/// Refused, each by its own word: a value that is no JSON object, or text that is not the JSON of
/// one, `wrong_type`; an object without one of the two members `required`, naming it; a member that
/// is no owner epoch or no whole number `unusable`, naming it.
pub fn pause_expectation(given: &Value) -> Result<SchedulingPauseExpectation, ExpectationRefused> {
    let refused = |problem, member| ExpectationRefused { problem, member };
    let no_object = || refused(ArgumentProblem::WrongType, None);
    let read = match given {
        Value::String(text) => Some(serde_json::from_str::<Value>(text).map_err(|_| no_object())?),
        _ => None,
    };
    let pause = read
        .as_ref()
        .unwrap_or(given)
        .as_object()
        .ok_or_else(no_object)?;
    let member = |name: &'static str| {
        pause
            .get(name)
            .ok_or_else(|| refused(ArgumentProblem::Required, Some(name)))
    };
    let owner_epoch = serde_json::from_value::<OwnerEpoch>(member(PAUSE_OWNER_EPOCH)?.clone())
        .map_err(|_| refused(ArgumentProblem::Unusable, Some(PAUSE_OWNER_EPOCH)))?;
    let revision = member(PAUSE_REVISION)?
        .as_u64()
        .ok_or_else(|| refused(ArgumentProblem::Unusable, Some(PAUSE_REVISION)))?;
    Ok(SchedulingPauseExpectation {
        owner_epoch,
        revision,
    })
}

/// MCP's answer of a resume: `{resumed}`.
pub fn resumed_answer(resumed: &RuntimeResult) -> Value {
    json!({"resumed": resumed})
}

/// #463 S1-7: `record start`'s status read on `client`: the reason of the pause it shows on the
/// instance `alias`, or none. A status the Runtime refuses, or does not answer, is the error.
pub fn instance_pause_reason(
    client: &RuntimeClient,
    alias: &str,
) -> Result<Option<SchedulingPauseReason>, RuntimeClientError> {
    let status = client.status()?;
    Ok(instance_pause(&status, alias).map(|pause| pause.pause_reason.clone()))
}

/// PAUSE-EXPIRY fix round 1 (`contracts/scheduling-pause.md`, "Persistence and expiry"):
/// `record start`'s status read on `client`: the pause the instance `alias` shows, or none; a
/// status the Runtime refuses, or does not answer, is the error. Its deadline
/// (`expires_at_unix_ms`) tells a pause the recording may borrow (none) from one it may not
/// ([`held_until_deadline`]).
pub fn instance_pause_shown(
    client: &RuntimeClient,
    alias: &str,
) -> Result<Option<InstancePauseState>, RuntimeClientError> {
    let status = client.status()?;
    Ok(instance_pause(&status, alias).cloned())
}

/// PAUSE-EXPIRY fix round 1 (the coordinator's ruling: no tool borrows a pause that ends by
/// itself, which would end in the middle of its work): the failure of a tool's hold that finds the
/// instance it would hold or borrow paused with a deadline, `deadline` that pause's and `reason`
/// its reason: `scheduling_pause_held_until_deadline`, the code the Runtime denies a tool's pause
/// of that instance with, its values `pause_reason` and `due_at_unix_ms`. The hold ends its step
/// with it before it pauses anything.
pub fn held_until_deadline(reason: &SchedulingPauseReason, deadline: u64) -> Outcome {
    Outcome::new(SharedCode::SchedulingPauseHeldUntilDeadline)
        .pause_reason(reason.as_str())
        .due_at_unix_ms(deadline)
}

/// #463 S1-7: `record start`'s pause of the instance `alias` on `client` for the recording's own
/// reason `hold`, with the `pause` row's drain ([`LAB_PAUSE_DRAIN_TIMEOUT_MS`]): the answer waits
/// for a run in flight to end (the client waits for the receipt the drain, the pause's checkpoint
/// grace and its IO timeout, with no shorter bound of its own). The Runtime's result. #480 PG-2c: a
/// tool's hold, so `quiet_or_lift`, set here and never a parameter: the instance quiet within that
/// time, or the pause fails and is lifted (a shutdown too), so `scheduling_pause_kept_at_shutdown`
/// never answers it. HOLD-WAIT: the hold asks no run to stop; a run still in flight at the end of
/// that time fails it `scheduling_pause_drain_incomplete` (`count` the runs) and goes on, nothing
/// held. Fix round 1 (item 9): the result with its receipt's outcome, which the hold reads
/// ([`answered_unquiet`]).
pub fn pause_for_recording(
    client: &RuntimeClient,
    alias: &str,
    hold: SchedulingPauseReason,
) -> Result<SchedulingPauseAnswer, RuntimeClientError> {
    pause_tool_hold(client, alias, hold, None)
}

/// #517 TAKEOVER: a tool's hold of the instance `alias` on `client` for the tool's own reason
/// `hold`, as [`pause_for_recording`] pauses it (the `pause` row's drain, `quiet_or_lift`, the same
/// receipt wait), and with `expires_at_unix_ms` a deadline of the Runtime's clock at which the
/// Runtime lifts it by itself (PAUSE-EXPIRY, `runtime-client` 28: the client's one call that writes
/// the member). Without a deadline the request is the recording's, byte for byte.
pub fn pause_tool_hold(
    client: &RuntimeClient,
    alias: &str,
    hold: SchedulingPauseReason,
    expires_at_unix_ms: Option<u64>,
) -> Result<SchedulingPauseAnswer, RuntimeClientError> {
    match expires_at_unix_ms {
        None => client.pause_scheduling_as(
            pause_scope(Some(alias.to_owned())),
            hold,
            LAB_PAUSE_DRAIN_TIMEOUT_MS,
            SchedulingPauseMode::QuietOrLift,
        ),
        Some(deadline) => {
            client.pause_scheduling_expiring_as(alias, hold, LAB_PAUSE_DRAIN_TIMEOUT_MS, deadline)
        }
    }
}

/// #480 PG-2c fix round 1 (item 9): whether a tool's hold's pause, answered Completed, did not get
/// its instance quiet: its receipt's outcome has a cause under its success code (one of the
/// informing causes `scheduling_pause_standing`, `scheduling_pause_kept_at_shutdown`,
/// `scheduling_pause_lifted_by_resume`, which only a person's pause, `stand`, is given). With
/// `quiet_or_lift` a Runtime never answers so; a hold that meets it fails as its other failures of
/// its pause do. Decided by the presence of a cause, never by its code.
pub fn answered_unquiet(answer: &SchedulingPauseAnswer) -> bool {
    !answer.outcome.causes().is_empty()
}

/// #480 PG-2c fix round 2 (item 3; one code, one cause): the failure of a tool's hold whose pause
/// was answered before its instance was quiet ([`answered_unquiet`]), `None` for a quiet answer:
/// `scheduling_hold_not_quiet`, an error that refuses the hold, whose values are what the receipt
/// said and nothing else: `receipt_cause` the code of its cause, `pause_stage` and `in_the_way` as
/// that cause carried them (each left out where the cause carried none this build reads).
pub fn hold_not_quiet(answer: &SchedulingPauseAnswer) -> Option<Outcome> {
    let cause = answer.outcome.causes().first()?.outcome();
    let mut failure = Outcome::new(ActingctlCode::SchedulingHoldNotQuiet);
    if let Some(code) = cause.code().registered() {
        failure = failure.receipt_cause(code);
    }
    if let Some(stage) = cause
        .value("pause_stage")
        .and_then(|stage| serde_json::from_value::<InstancePauseStage>(stage.clone()).ok())
    {
        failure = failure.pause_stage(stage);
    }
    if let Some(in_the_way) = cause
        .value("in_the_way")
        .and_then(|words| serde_json::from_value::<Vec<PauseObstacle>>(words.clone()).ok())
    {
        failure = failure.in_the_way(in_the_way);
    }
    Some(failure)
}

/// #480 PG-2a: what the failure of a pause says about the pause, by the Runtime's own receipt of
/// it, which the client keeps as the received one, and that receipt's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedPause {
    /// The receipt is `Denied`: by the pause's rules (`contracts/scheduling-pause.md`) the Runtime
    /// denies a pause only before its gate closes (the request's own checks, an instance that is
    /// unknown or a fixture's, `scheduling_already_paused`); every failure after that is `Failed`,
    /// a poisoned request included. The request changed nothing, and no pause of it stands.
    Refused,
    /// The receipt is `Failed`: a stage of the pause failed, which lifts the gate it closed (the
    /// recording's hold is `quiet_or_lift` since #480 PG-2c, so no shutdown keeps it), but a
    /// poisoned lift may leave it. Whether a pause stands is not in the receipt: the status tells.
    Failed,
    /// No receipt of the Runtime's (the connection lost, the wait for the receipt ended, a receipt
    /// that did not match the request): whether the pause was made is not known.
    Unanswered,
}

/// #480 PG-2a (in the place of fix round 2's `pause_refused`, which took every received receipt
/// for a pause that left nothing): what the failure `error` of a pause says about it, by the state
/// of the receipt it carries ([`FailedPause`]).
pub fn failed_pause(error: &RuntimeClientError) -> FailedPause {
    match error.received_receipt().map(RuntimeReceipt::state) {
        Some(RuntimeReceiptState::Denied) => FailedPause::Refused,
        Some(_) => FailedPause::Failed,
        None => FailedPause::Unanswered,
    }
}

/// #463 S1-7: what the release of a recording's own hold did.
#[derive(Debug)]
pub enum RecordingHoldReleased {
    /// The instance's pause that showed the hold's reason was resumed by the pause it showed: the
    /// Runtime's result.
    Resumed(Box<RuntimeResult>),
    /// No pause of the instance showed the hold's reason: the reason of the pause it showed
    /// instead (another party's), or none. Nothing was sent.
    Gone(Option<SchedulingPauseReason>),
}

/// #463 S1-7: the release of the recording's own hold `hold` on the instance `alias`, as the
/// rescue module's `release_own` releases its own: one status read; only the instance's pause
/// that shows exactly `hold` is resumed, by the pause it shows now (that owner epoch, that
/// revision: the Runtime's restore numbers every pause anew, so a remembered revision is not
/// enough); a pause with another reason, or none, is left as it is. A status or resume the
/// Runtime refuses, or does not answer, is the error: the hold stays.
pub fn release_recording_hold(
    client: &RuntimeClient,
    alias: &str,
    hold: &SchedulingPauseReason,
) -> Result<RecordingHoldReleased, RuntimeClientError> {
    release_hold_where(client, alias, |pause| pause.pause_reason == *hold)
}

/// #517 TAKEOVER fix round 1: [`release_recording_hold`] of a hold that `own` tells from every
/// other pause (a takeover's: its own reason and its own deadline): one status read; only the
/// instance's pause that `own` takes for the caller's is resumed, by the pause it shows now; any
/// other pause, or none, is left as it is, its reason answered. A status or resume the Runtime
/// refuses, or does not answer, is the error: the hold stays.
pub fn release_hold_where(
    client: &RuntimeClient,
    alias: &str,
    own: impl Fn(&InstancePauseState) -> bool,
) -> Result<RecordingHoldReleased, RuntimeClientError> {
    let status = client.status()?;
    let shown = instance_pause(&status, alias);
    let pause = match shown {
        Some(pause) if own(pause) => pause,
        _ => {
            return Ok(RecordingHoldReleased::Gone(
                shown.map(|pause| pause.pause_reason.clone()),
            ));
        }
    };
    let expected = SchedulingPauseExpectation {
        owner_epoch: status.owner_epoch(),
        revision: pause.revision,
    };
    resume_expected(client, pause_scope(Some(alias.to_owned())), expected)
        .map(|resumed| RecordingHoldReleased::Resumed(Box::new(resumed)))
}

/// #463 S1-7: whether one status read shows the scheduling of the instance `alias` paused: its
/// own pause, or the global pause.
pub fn instance_scheduling_paused(
    client: &RuntimeClient,
    alias: &str,
) -> Result<bool, RuntimeClientError> {
    let status = client.status()?;
    Ok(status.scheduling_pause().is_some() || instance_pause(&status, alias).is_some())
}

/// The pause the status `status` shows on the instance `alias`, if any.
pub(crate) fn instance_pause<'a>(
    status: &'a RuntimeControlPlaneStatus,
    alias: &str,
) -> Option<&'a InstancePauseState> {
    status
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == alias)
        .and_then(|instance| instance.pause())
}

/// Why `offset` published nothing.
#[derive(Debug)]
pub enum OffsetFailure {
    /// The Runtime refused a request (its receipt's outcome on top), or did not answer.
    Runtime(RuntimeClientError),
    /// The runtime status lists no instance with this alias.
    InstanceUnknown(String),
    /// Without an instance: the registered instances do not name exactly one configured game.
    ScopeAmbiguous,
    /// The task identifier cannot form a valid priority offset record.
    Invalid(SanitizationError),
    /// The system clock is before the Unix epoch or out of range.
    Clock,
}

/// One priority offset `offset` published.
pub struct PublishedOffset {
    pub event_id: EventId,
    pub scope: FactScope,
    pub key: String,
    pub offset_milli: i64,
}

impl PublishedOffset {
    /// The answer: `{event_id, scope, key, offset_milli}`; a member that does not encode is the
    /// encoder's error.
    pub fn answer(&self) -> Result<Map<String, Value>, serde_json::Error> {
        let mut answer = Map::new();
        answer.insert("event_id".to_owned(), encoded(&self.event_id)?);
        answer.insert("scope".to_owned(), encoded(&self.scope)?);
        answer.insert("key".to_owned(), encoded(&self.key)?);
        answer.insert("offset_milli".to_owned(), encoded(&self.offset_milli)?);
        Ok(answer)
    }
}

/// One member of an answer, encoded.
fn encoded(value: &impl Serialize) -> Result<Value, serde_json::Error> {
    serde_json::to_value(value)
}

/// `offset`: the priority offset `offset_milli` of the task `task_id`, on the instance
/// `instance_alias` or, without one, on every instance of the configured game (the registered
/// instances must name exactly one), after one status read.
pub fn offset(
    client: &RuntimeClient,
    task_id: &str,
    offset_milli: i64,
    instance_alias: Option<&str>,
) -> Result<PublishedOffset, OffsetFailure> {
    let status = client.status().map_err(OffsetFailure::Runtime)?;
    let scope = match instance_alias {
        Some(alias) => {
            if !status
                .instances()
                .iter()
                .any(|registered| registered.instance_alias() == alias)
            {
                return Err(OffsetFailure::InstanceUnknown(alias.to_owned()));
            }
            FactScope::Instance {
                instance_id: alias.to_owned(),
            }
        }
        // A task-level offset applies to every instance of the configured game; the registered
        // instances must name exactly one.
        None => {
            let games = status
                .instances()
                .iter()
                .map(|registered| registered.game_id())
                .collect::<Vec<_>>();
            match games.first() {
                Some(Some(game_id)) if games.iter().all(|game| *game == Some(*game_id)) => {
                    FactScope::Game {
                        game_id: (*game_id).to_owned(),
                    }
                }
                _ => return Err(OffsetFailure::ScopeAmbiguous),
            }
        }
    };
    let observed_at_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .filter(|millis| *millis > 0)
        .ok_or(OffsetFailure::Clock)?;
    let record = FactRecord::priority_offset(
        scope,
        task_id,
        offset_milli,
        observed_at_unix_ms,
        TASK_OFFSET_DETECTOR,
    )
    .map_err(OffsetFailure::Invalid)?;
    let (scope, key) = (record.scope.clone(), record.key.clone());
    let event_id = client
        .publish_facts(FactObservation {
            records: vec![record],
        })
        .map_err(OffsetFailure::Runtime)?;
    Ok(PublishedOffset {
        event_id,
        scope,
        key,
        offset_milli,
    })
}
