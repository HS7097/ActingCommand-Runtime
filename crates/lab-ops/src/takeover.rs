// SPDX-License-Identifier: AGPL-3.0-only

//! #517 TAKEOVER (`contracts/lab-two-entries.md` §9.3, "Taking an application over";
//! `contracts/scheduling-pause.md`, "Persistence and expiry"): an agent takes an application over
//! for some minutes, plays it by hand, and hands it back. The rows `takeover` and `handback` hold
//! the scheduler off every member of the application's device with a tool's hold that the Runtime
//! lifts by itself at a deadline (PAUSE-EXPIRY), and release only what a takeover holds. Nothing
//! here waits for the deadline, keeps a state of its own or runs in the background.
//!
//! - **The members** ([`members`]): the application named and every other one the configuration in
//!   effect puts in its device group, read from the Runtime's configuration facts
//!   (`config.parameters.instance`, the rows `instance.<instance id>.device_group`) beside one
//!   status read; no device is asked. An application whose entry names no group is alone on its
//!   device.
//! - **The deadline**: the moment the Runtime sampled the status (its own clock) and `minutes`
//!   later.
//! - **Take** ([`take`]): one status read and one facts read, nothing sent before both. A member
//!   another party holds with a deadline refuses the whole takeover
//!   (`scheduling_pause_held_until_deadline`, that pause's reason and deadline and the member),
//!   nothing held. A member a takeover holds already keeps that pause and its deadline (no
//!   renewal), and its deadline is the one every member taken now takes. A member another party
//!   holds without a deadline (a person's pause, another tool's) is borrowed: nothing is sent for
//!   it, and nothing of this module ever releases it. Every other member is held as a recording's
//!   hold holds its instance (`scheduling::pause_tool_hold`: the `pause` row's drain,
//!   `quiet_or_lift`) with the deadline, one after another. A pause that fails, or that is answered
//!   before its member is quiet, undoes the call: each pause it made is released by its reason as a
//!   recording's end releases its own (`scheduling::release_recording_hold`), and the failure says
//!   what was released and what is kept (a kept pause still ends at the deadline).
//! - **Hand back** ([`hand_back`]): for each member, only a pause with the takeover's reason is
//!   resumed, by the pause the status shows then (that owner epoch, that revision); a member that
//!   shows none, another party's pause, or a pause that changed before the resume reached the
//!   Runtime, is `already_gone`, which is no failure. Nothing goes back to a home page.

use crate::cli_line::{self, Exit};
use crate::codes::ActingctlCode;
use crate::instance_selector::{self, SelectorMiss};
use crate::runtime_facts;
use crate::scheduling::{self, FailedPause, RecordingHoldReleased};
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    FactScalar, FactValue, InstancePauseState, MIN_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS,
    RuntimeControlPlaneStatus, RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus,
    RuntimeReceiptState, RuntimeResult, SchedulingPauseReason, config_parameters_fact_key,
};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError, SchedulingPauseAnswer};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The two rows.
pub const TAKEOVER: &str = "takeover";
pub const HANDBACK: &str = "handback";
/// The reason of every takeover's pause: one fixed word, by which any reader of the status knows a
/// takeover's pause, and by which a hand-back finds it.
pub const TAKEOVER_REASON: &str = "lab-takeover";
const MINUTE_MS: u64 = 60_000;
/// `minutes` at least: the Runtime's lower bound of a deadline (a minute ahead of its clock when it
/// takes the request) and one minute more for the way there, from the status read to each pause.
/// A member whose drain outlasts that margin leaves the next member's pause a deadline the Runtime
/// refuses (`invalid_scheduling_pause_expiry`), and the call is undone: take longer then.
pub const MIN_MINUTES: u64 = MIN_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS / MINUTE_MS + 1;
/// `minutes` at most (the coordinator's work order of 12-16).
pub const MAX_MINUTES: u64 = 240;
/// `minutes` when not given (the same work order).
pub const DEFAULT_MINUTES: u64 = 30;

/// A member's hold in `takeover`'s answer: held by this call, held by a takeover before it, or
/// another party's pause borrowed.
const TAKEN: &str = "taken";
const ALREADY_TAKEN: &str = "already_taken";
const BORROWED: &str = "borrowed";
/// A member's release in `handback`'s answer: the takeover's pause resumed, no takeover's pause
/// there any more, or the takeover's pause kept by a resume that failed.
const RESUMED: &str = "resumed";
const ALREADY_GONE: &str = "already_gone";
const KEPT: &str = "kept";
/// The Runtime's refusals of a conditional resume whose pause changed after the status read (a
/// code of the runtime host, which lab-ops does not depend on): what the hand-back read is gone.
const CHANGED_BEFORE_THE_RESUME: [&str; 3] = [
    "scheduling_pause_owner_epoch_mismatch",
    "scheduling_pause_revision_mismatch",
    "scheduling_not_paused",
];

/// Why a row answered no success: its line's outcome, the developer text, and what the call did
/// before it failed (the line's members beside the outcome), when it did anything.
#[derive(Debug)]
pub struct Refusal {
    pub outcome: Outcome,
    pub text: Option<String>,
    pub answer: Option<Map<String, Value>>,
}

impl Refusal {
    /// The refusal as the row's line: non-zero, with what the call did beside the outcome.
    pub fn into_exit(self) -> Exit {
        cli_line::finish(self.answer, &self.outcome, true, self.text.as_deref())
    }

    fn runtime(error: &RuntimeClientError) -> Self {
        Self {
            outcome: error.outcome(),
            text: Some(error.to_string()),
            answer: None,
        }
    }

    fn of(outcome: Outcome, text: &str) -> Self {
        Self {
            outcome,
            text: Some(text.to_owned()),
            answer: None,
        }
    }
}

/// The takeover's reason as the Runtime takes it.
fn takeover_reason() -> Result<SchedulingPauseReason, Refusal> {
    SchedulingPauseReason::new(TAKEOVER_REASON).map_err(|error| {
        Refusal::of(
            Outcome::new(error.code()),
            "the takeover's reason is no scheduling pause reason",
        )
    })
}

/// `takeover <instance> [--minutes <n>]` on `client`: the application `selector` names and every
/// other member of its device held from the scheduler until one deadline, `minutes` after the
/// status read on the Runtime's clock; `root` the install root, whose manifest says how its
/// Runtime's facts are read (`runtime_facts::read`). The answer: `{instance, expires_at_unix_ms,
/// members}`, each member `{alias, hold, revision?, expires_at_unix_ms?, pause_reason?}`.
pub fn take(
    client: &RuntimeClient,
    selector: &str,
    minutes: u64,
    root: Option<&Path>,
) -> Result<Map<String, Value>, Refusal> {
    let reason = takeover_reason()?;
    let status = client.status().map_err(|error| Refusal::runtime(&error))?;
    let named = select(&status, selector)?;
    let members = members_of(client, &status, named, root)?;
    // Another party's pause with a deadline would end in the middle of the takeover: nothing is
    // held, nothing is sent.
    for member in &members {
        if let Some(pause) = member.pause().filter(|pause| pause.pause_reason != reason)
            && let Some(deadline) = pause.expires_at_unix_ms
        {
            return Err(Refusal::of(
                scheduling::held_until_deadline(&pause.pause_reason, deadline)
                    .alias(member.instance_alias()),
                "another party holds a member of the application's device until a deadline: \
                 take it over after that hold ends",
            ));
        }
    }
    // No renewal: a takeover that holds a member already keeps its deadline, and the members
    // taken now take it too.
    let deadline = match members
        .iter()
        .filter_map(|member| own_pause(member, &reason))
        .filter_map(|pause| pause.expires_at_unix_ms)
        .min()
    {
        Some(deadline) => deadline,
        None => runtime_now(&status)?.saturating_add(minutes.saturating_mul(MINUTE_MS)),
    };
    let mut rows = Vec::new();
    let mut taken = Vec::new();
    let mut own = false;
    for member in &members {
        let alias = member.instance_alias();
        match member.pause() {
            Some(pause) if pause.pause_reason == reason => {
                own = true;
                rows.push(already_taken(alias, pause));
            }
            Some(pause) => rows.push(borrowed(alias, &pause.pause_reason)),
            None => {
                let paused =
                    hold(client, alias, &reason, deadline).map_err(|(refusal, may_stand)| {
                        let failed = Failed {
                            named: named.instance_alias(),
                            member: alias,
                            deadline,
                            may_stand,
                        };
                        undone(client, failed, &taken, &reason, refusal)
                    })?;
                own = true;
                taken.push(alias.to_owned());
                rows.push(taken_now(alias, &paused.result, deadline));
            }
        }
    }
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(named.instance_alias()));
    answer.insert(
        "expires_at_unix_ms".to_owned(),
        if own { json!(deadline) } else { Value::Null },
    );
    answer.insert("members".to_owned(), Value::Array(rows));
    Ok(answer)
}

/// `handback <instance>` on `client`: on every member of the device of the application `selector`
/// names, the takeover's pause resumed by the pause the status shows then; every other pause left
/// as it is. The answer: `{instance, members}`, each member `{alias, release, resumed?,
/// pause_reason?, outcome?}`. A resume the Runtime refuses for another reason than a pause that
/// changed, or does not answer, fails the row after every member was asked, the members beside the
/// first such failure.
pub fn hand_back(
    client: &RuntimeClient,
    selector: &str,
    root: Option<&Path>,
) -> Result<Map<String, Value>, Refusal> {
    let reason = takeover_reason()?;
    let status = client.status().map_err(|error| Refusal::runtime(&error))?;
    let named = select(&status, selector)?;
    let members = members_of(client, &status, named, root)?;
    let mut rows = Vec::new();
    let mut failed = None;
    for member in &members {
        let alias = member.instance_alias();
        let mut row = Map::new();
        row.insert("alias".to_owned(), json!(alias));
        match scheduling::release_recording_hold(client, alias, &reason) {
            Ok(RecordingHoldReleased::Resumed(resumed)) => {
                row.insert("release".to_owned(), json!(RESUMED));
                row.insert("resumed".to_owned(), json!(resumed));
            }
            Ok(RecordingHoldReleased::Gone(shown)) => {
                row.insert("release".to_owned(), json!(ALREADY_GONE));
                if let Some(shown) = shown {
                    row.insert("pause_reason".to_owned(), json!(shown));
                }
            }
            Err(error) if changed_before_the_resume(&error) => {
                row.insert("release".to_owned(), json!(ALREADY_GONE));
            }
            Err(error) => {
                row.insert("release".to_owned(), json!(KEPT));
                row.insert("outcome".to_owned(), outcome_value(&error.outcome()));
                if failed.is_none() {
                    failed = Some(error);
                }
            }
        }
        rows.push(Value::Object(row));
    }
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(named.instance_alias()));
    answer.insert("members".to_owned(), Value::Array(rows));
    match failed {
        None => Ok(answer),
        Some(error) => Err(Refusal {
            answer: Some(answer),
            ..Refusal::runtime(&error)
        }),
    }
}

/// The members of the device of the application `named`, `named` first and then the others in the
/// status's order: every application of `status` whose configuration row
/// `instance.<instance id>.device_group` in `facts` (the record `config.parameters.instance`)
/// names the group `named`'s names; `named` alone when its row names none. A snapshot without the
/// record is `config_facts_missing`; a record that is no row list, or a group row whose value is
/// no text, is `invalid_fact_snapshot_record`.
pub fn members<'s>(
    status: &'s RuntimeControlPlaneStatus,
    named: &'s RuntimeInstanceStatus,
    facts: &RuntimeFactSnapshot,
) -> Result<Vec<&'s RuntimeInstanceStatus>, Outcome> {
    let section = config_parameters_fact_key(actingcommand_runtime_config::INSTANCE_SECTION);
    let record = facts
        .records
        .iter()
        .find(|record| record.key == section && record.scope == RuntimeFactScope::Runtime)
        .ok_or_else(|| Outcome::new(ActingctlCode::ConfigFactsMissing))?;
    let FactValue::RecordList(rows) = &record.value else {
        return Err(Outcome::new(SanitizationCode::InvalidFactSnapshotRecord));
    };
    let Some(group) = device_group(rows, named)? else {
        return Ok(vec![named]);
    };
    let mut members = vec![named];
    for instance in status.instances() {
        if instance.instance_alias() != named.instance_alias()
            && device_group(rows, instance)? == Some(group)
        {
            members.push(instance);
        }
    }
    Ok(members)
}

/// The device group the configuration row of `instance` names among `rows`, `None` without a row.
fn device_group<'f>(
    rows: &'f [BTreeMap<String, FactScalar>],
    instance: &RuntimeInstanceStatus,
) -> Result<Option<&'f str>, Outcome> {
    let key = actingcommand_runtime_config::instance_key(
        &id_text(instance),
        actingcommand_runtime_config::DEVICE_GROUP,
    );
    let Some(row) = rows
        .iter()
        .find(|row| matches!(row.get("key"), Some(FactScalar::String(name)) if *name == key))
    else {
        return Ok(None);
    };
    match row.get("value") {
        Some(FactScalar::String(group)) => Ok(Some(group.as_str())),
        _ => Err(Outcome::new(SanitizationCode::InvalidFactSnapshotRecord)),
    }
}

/// The registry id of `instance` as its configuration keys name it.
fn id_text(instance: &RuntimeInstanceStatus) -> String {
    match json!(instance.instance_id()) {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// The application `selector` names (an alias, an `instance_id` or an ADB port) in `status`.
fn select<'s>(
    status: &'s RuntimeControlPlaneStatus,
    selector: &str,
) -> Result<&'s RuntimeInstanceStatus, Refusal> {
    instance_selector::select(status.instances(), selector).map_err(|miss| {
        Refusal::of(
            miss.outcome(selector),
            match miss {
                SelectorMiss::Unknown => "the runtime status lists no instance with that alias",
                SelectorMiss::Ambiguous => {
                    "more than one instance of the runtime status matches that selector"
                }
            },
        )
    })
}

/// [`members`] of the device of `named`, its facts read on `client` the way the Runtime of the
/// install root `root` allows.
fn members_of<'s>(
    client: &RuntimeClient,
    status: &'s RuntimeControlPlaneStatus,
    named: &'s RuntimeInstanceStatus,
    root: Option<&Path>,
) -> Result<Vec<&'s RuntimeInstanceStatus>, Refusal> {
    let section = config_parameters_fact_key(actingcommand_runtime_config::INSTANCE_SECTION);
    let read = runtime_facts::read(client, std::slice::from_ref(&section), root)
        .map_err(|error| Refusal::runtime(&error))?;
    members(status, named, &read.snapshot).map_err(|outcome| {
        Refusal::of(
            outcome,
            "the Runtime's configuration facts do not say which applications share the device",
        )
    })
}

/// The Runtime's clock when it sampled `status`; this process's clock for a status that carries no
/// sample.
fn runtime_now(status: &RuntimeControlPlaneStatus) -> Result<u64, Refusal> {
    if let Some(source) = status.source() {
        return Ok(source.sampled_completed_at_unix_ms);
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .ok_or_else(|| {
            Refusal::of(
                Outcome::new(ActingctlCode::ClockUnavailable),
                "the system clock is before the Unix epoch or out of range",
            )
        })
}

/// The pause of `member` when a takeover holds it.
fn own_pause<'s>(
    member: &'s RuntimeInstanceStatus,
    reason: &SchedulingPauseReason,
) -> Option<&'s InstancePauseState> {
    member.pause().filter(|pause| pause.pause_reason == *reason)
}

/// The answer's row of a member this call held, at the revision its pause answered.
fn taken_now(alias: &str, paused: &RuntimeResult, deadline: u64) -> Value {
    let mut row = Map::new();
    row.insert("alias".to_owned(), json!(alias));
    row.insert("hold".to_owned(), json!(TAKEN));
    if let RuntimeResult::SchedulingPaused { revision, .. } = paused {
        row.insert("revision".to_owned(), json!(revision));
    }
    row.insert("expires_at_unix_ms".to_owned(), json!(deadline));
    Value::Object(row)
}

/// The answer's row of a member a takeover held before this call, its pause unchanged.
fn already_taken(alias: &str, pause: &InstancePauseState) -> Value {
    let mut row = Map::new();
    row.insert("alias".to_owned(), json!(alias));
    row.insert("hold".to_owned(), json!(ALREADY_TAKEN));
    row.insert("revision".to_owned(), json!(pause.revision));
    row.insert(
        "expires_at_unix_ms".to_owned(),
        json!(pause.expires_at_unix_ms),
    );
    Value::Object(row)
}

/// The answer's row of a member another party's pause holds, borrowed.
fn borrowed(alias: &str, reason: &SchedulingPauseReason) -> Value {
    let mut row = Map::new();
    row.insert("alias".to_owned(), json!(alias));
    row.insert("hold".to_owned(), json!(BORROWED));
    row.insert("pause_reason".to_owned(), json!(reason));
    Value::Object(row)
}

/// The member `alias` held on `client` with the takeover's reason until `deadline`, as a
/// recording's hold holds its instance (`scheduling::pause_tool_hold`). A pause that failed, or
/// that was answered before the member was quiet (`scheduling_hold_not_quiet`), is the refusal,
/// with whether a pause with the reason may stand on the member after it: not when the Runtime
/// denied it before its gate closed.
fn hold(
    client: &RuntimeClient,
    alias: &str,
    reason: &SchedulingPauseReason,
    deadline: u64,
) -> Result<SchedulingPauseAnswer, (Refusal, bool)> {
    let paused = scheduling::pause_tool_hold(client, alias, reason.clone(), Some(deadline))
        .map_err(|error| {
            let may_stand = scheduling::failed_pause(&error) != FailedPause::Refused;
            (Refusal::runtime(&error), may_stand)
        })?;
    match scheduling::hold_not_quiet(&paused) {
        None => Ok(paused),
        Some(failure) => Err((
            Refusal::of(
                failure,
                "the Runtime answered the takeover's pause before the member was quiet",
            ),
            true,
        )),
    }
}

/// The member whose pause failed: the application named, the member, the deadline, and whether a
/// pause with the takeover's reason may stand on it (its pause was not refused before its gate
/// closed).
struct Failed<'a> {
    named: &'a str,
    member: &'a str,
    deadline: u64,
    may_stand: bool,
}

/// The call undone after the pause of `failed.member` failed (`refusal`): every member in `taken`,
/// and the failed member when a pause may stand on it, released by the takeover's reason
/// (`scheduling::release_recording_hold`). The refusal carries `{instance, member,
/// expires_at_unix_ms, released, kept}`: `released` the members whose pause was resumed again,
/// `kept` each one whose release failed with its outcome (its pause ends at the deadline).
fn undone(
    client: &RuntimeClient,
    failed: Failed<'_>,
    taken: &[String],
    reason: &SchedulingPauseReason,
    mut refusal: Refusal,
) -> Refusal {
    let mut released = Vec::new();
    let mut kept = Vec::new();
    let failed_member = failed.may_stand.then_some(failed.member);
    for alias in taken.iter().map(String::as_str).chain(failed_member) {
        match scheduling::release_recording_hold(client, alias, reason) {
            Ok(RecordingHoldReleased::Resumed(_)) => released.push(json!(alias)),
            Ok(RecordingHoldReleased::Gone(_)) => {}
            Err(error) => {
                kept.push(json!({"alias": alias, "outcome": outcome_value(&error.outcome())}));
            }
        }
    }
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(failed.named));
    answer.insert("member".to_owned(), json!(failed.member));
    answer.insert("expires_at_unix_ms".to_owned(), json!(failed.deadline));
    answer.insert("released".to_owned(), Value::Array(released));
    answer.insert("kept".to_owned(), Value::Array(kept));
    refusal.answer = Some(answer);
    refusal
}

/// Whether `error` is the Runtime's refusal of a conditional resume whose pause changed after the
/// status read: it ended at its deadline, a person's pause took its place, or another hand lifted
/// it.
fn changed_before_the_resume(error: &RuntimeClientError) -> bool {
    error
        .received_receipt()
        .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied)
        && error
            .receipt_outcome()
            .is_some_and(|outcome| CHANGED_BEFORE_THE_RESUME.contains(&outcome.code().as_str()))
}

/// An outcome as an answer's value, in the detail `ACTINGCOMMAND_DETAIL` asks for.
fn outcome_value(outcome: &Outcome) -> Value {
    cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(Detail::Full))
}
