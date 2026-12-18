// SPDX-License-Identifier: AGPL-3.0-only

//! #517 TAKEOVER (`contracts/lab-two-entries.md` §9.3, "Taking an application over";
//! `contracts/scheduling-pause.md`, "Persistence and expiry"): an agent takes an application over
//! for some minutes, plays it by hand, and hands it back. The rows `takeover` and `handback` (the
//! debugging module's, entry `lab` only; fix round 1) hold the scheduler off every member of the
//! application's device with a tool's hold that the Runtime lifts by itself at a deadline
//! (PAUSE-EXPIRY), and release only what one takeover holds. Nothing here waits for the deadline,
//! keeps a state of its own or runs in the background.
//!
//! - **The members** ([`members`]): the application named and every other one the configuration in
//!   effect puts in its device group, read from the Runtime's configuration facts
//!   (each instance's own `config.parameters.instance.<instance id>` since Workflow #515
//!   INSTANCE-FACTS, read by their one prefix, the rows `instance.<instance id>.device_group`)
//!   beside one status read; no device is asked. An application whose entry names no group is
//!   alone on its device.
//! - **The deadline**: the moment the Runtime sampled the status (its own clock) and `minutes`
//!   later.
//! - **The takeover id** ([`TakeoverId`], fix round 1): each takeover's own reason,
//!   `lab-takeover-<deadline>`, the deadline in milliseconds of the Runtime's clock. Its answer
//!   gives it (`takeover`), and only a hand-back given it releases its holds: one takeover never
//!   releases another's.
//! - **Take** ([`take`]): one status read and one facts read, nothing sent before both. A member
//!   held with a deadline (another party's hold, another takeover, or an earlier takeover of the
//!   same agent: no takeover renews one) refuses the whole takeover
//!   (`scheduling_pause_held_until_deadline`, that pause's reason and deadline and the member),
//!   nothing held. A member another party holds without a deadline (a person's pause, another
//!   tool's, one whose reason only looks like a takeover's) is borrowed: nothing is sent for it,
//!   and nothing of this module ever releases it. Every other member is held as a recording's hold
//!   holds its instance (`scheduling::pause_tool_hold`: the `pause` row's drain, `quiet_or_lift`)
//!   with the takeover id and the deadline, one after another. A pause that fails, or that is
//!   answered before its member is quiet, undoes the call: each pause it made, and the failed
//!   member's where one may stand, is released as a hand-back releases it, and the failure names
//!   the takeover id, what was released and what is kept (a kept pause still ends at the deadline).
//! - **Hand back** ([`hand_back`]): for each member, only a pause with exactly the takeover id and
//!   exactly its deadline is resumed, by the pause the status shows then (that owner epoch, that
//!   revision); a member that shows none, or another pause, is `already_gone`, which is no failure.
//!   A resume the Runtime denies is read again: a member that shows the takeover's pause no more
//!   (it ended, or another hand changed it, after the read) is `already_gone` too; one that still
//!   shows it fails the row. Nothing goes back to a home page.

use crate::cli_line::{self, Exit};
use crate::codes::ActingctlCode;
use crate::instance_selector::{self, SelectorMiss};
use crate::runtime_facts;
use crate::scheduling::{self, FailedPause, RecordingHoldReleased};
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX, FactScalar, FactValue, InstancePauseState,
    MIN_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS, RuntimeControlPlaneStatus, RuntimeFactScope,
    RuntimeFactSnapshot, RuntimeInstanceStatus, RuntimeReceiptState, RuntimeResult,
    SchedulingPauseReason, config_instance_parameters_fact_key,
};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError, SchedulingPauseAnswer};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The two rows.
pub const TAKEOVER: &str = "takeover";
pub const HANDBACK: &str = "handback";
/// The beginning of every takeover id (fix round 1): `lab-takeover-` and the takeover's deadline.
pub const TAKEOVER_PREFIX: &str = "lab-takeover-";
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

/// A member's hold in `takeover`'s answer: held by this call, or another party's pause without a
/// deadline borrowed.
const TAKEN: &str = "taken";
const BORROWED: &str = "borrowed";
/// A member's release in `handback`'s answer: the takeover's pause resumed, no pause of the
/// takeover there any more, or the takeover's pause kept by a resume that failed.
const RESUMED: &str = "resumed";
const ALREADY_GONE: &str = "already_gone";
const KEPT: &str = "kept";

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

/// One takeover's identity (fix round 1): its reason, [`TAKEOVER_PREFIX`] and its deadline in
/// milliseconds of the Runtime's clock, which every member it holds carries, and that deadline.
/// `takeover` answers it (`takeover`); `handback --takeover` takes it.
#[derive(Debug, Clone)]
pub struct TakeoverId {
    reason: SchedulingPauseReason,
    deadline: u64,
}

impl TakeoverId {
    /// The takeover whose deadline is `deadline`.
    fn until(deadline: u64) -> Result<Self, Refusal> {
        SchedulingPauseReason::new(format!("{TAKEOVER_PREFIX}{deadline}"))
            .map(|reason| Self { reason, deadline })
            .map_err(|error| {
                Refusal::of(
                    Outcome::new(error.code()),
                    "the takeover id is no scheduling pause reason",
                )
            })
    }

    /// The takeover `text` names: [`TAKEOVER_PREFIX`] and the deadline's milliseconds as a takeover
    /// writes them (decimal digits, no sign, no leading zero); `None` for any other text.
    pub fn parse(text: &str) -> Option<Self> {
        let deadline = text.strip_prefix(TAKEOVER_PREFIX)?.parse::<u64>().ok()?;
        Self::until(deadline)
            .ok()
            .filter(|id| id.reason.as_str() == text)
    }

    /// Whether `pause` is this takeover's: exactly its reason and exactly its deadline.
    fn holds(&self, pause: &InstancePauseState) -> bool {
        pause.pause_reason == self.reason && pause.expires_at_unix_ms == Some(self.deadline)
    }
}

/// `takeover <instance> [--minutes <n>]` on `client`: the application `selector` names and every
/// other member of its device held from the scheduler until one deadline, `minutes` after the
/// status read on the Runtime's clock, under one new takeover id; `root` the install root, whose
/// manifest says how its Runtime's facts are read (`runtime_facts::read`). The answer: `{instance,
/// takeover, expires_at_unix_ms, members}` (the first two `null` when every member was borrowed),
/// each member `{alias, hold, revision?, expires_at_unix_ms?, pause_reason?}`.
pub fn take(
    client: &RuntimeClient,
    selector: &str,
    minutes: u64,
    root: Option<&Path>,
) -> Result<Map<String, Value>, Refusal> {
    let status = client.status().map_err(|error| Refusal::runtime(&error))?;
    let named = select(&status, selector)?;
    let members = members_of(client, &status, named, root)?;
    // A pause with a deadline would end in the middle of the takeover, and no takeover renews
    // another, the same agent's earlier one included: nothing is held, nothing is sent.
    for member in &members {
        if let Some(pause) = member.pause()
            && let Some(deadline) = pause.expires_at_unix_ms
        {
            return Err(Refusal::of(
                scheduling::held_until_deadline(&pause.pause_reason, deadline)
                    .alias(member.instance_alias()),
                "a member of the application's device is held until a deadline (another party's \
                 hold or a takeover, its pause_reason): take it over after that hold ends or is \
                 handed back",
            ));
        }
    }
    let deadline = runtime_now(&status)?.saturating_add(minutes.saturating_mul(MINUTE_MS));
    let id = TakeoverId::until(deadline)?;
    let mut rows = Vec::new();
    let mut taken = Vec::new();
    for member in &members {
        let alias = member.instance_alias();
        match member.pause() {
            Some(pause) => rows.push(borrowed(alias, &pause.pause_reason)),
            None => {
                let paused = hold(client, alias, &id).map_err(|(refusal, may_stand)| {
                    let failed = Failed {
                        named: named.instance_alias(),
                        member: alias,
                        may_stand,
                    };
                    undone(client, failed, &taken, &id, refusal)
                })?;
                taken.push(alias.to_owned());
                rows.push(taken_now(alias, &paused.result, deadline));
            }
        }
    }
    let held = !taken.is_empty();
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(named.instance_alias()));
    answer.insert(
        "takeover".to_owned(),
        if held { json!(id.reason) } else { Value::Null },
    );
    answer.insert(
        "expires_at_unix_ms".to_owned(),
        if held { json!(deadline) } else { Value::Null },
    );
    answer.insert("members".to_owned(), Value::Array(rows));
    Ok(answer)
}

/// `handback <instance> --takeover <id>` on `client`: on every member of the device of the
/// application `selector` names, the pause of the takeover `id` (its reason and its deadline both)
/// resumed by the pause the status shows then; every other pause left as it is. The answer:
/// `{instance, members}`, each member `{alias, release, resumed?, pause_reason?, outcome?}`. A
/// resume the Runtime denies while the member still shows the takeover's pause, refuses otherwise
/// or does not answer, fails the row after every member was asked, the members beside the first
/// such failure.
pub fn hand_back(
    client: &RuntimeClient,
    selector: &str,
    id: &TakeoverId,
    root: Option<&Path>,
) -> Result<Map<String, Value>, Refusal> {
    let status = client.status().map_err(|error| Refusal::runtime(&error))?;
    let named = select(&status, selector)?;
    let members = members_of(client, &status, named, root)?;
    let mut rows = Vec::new();
    let mut failed = None;
    for member in &members {
        let alias = member.instance_alias();
        let mut row = Map::new();
        row.insert("alias".to_owned(), json!(alias));
        let gone = match scheduling::release_hold_where(client, alias, |pause| id.holds(pause)) {
            Ok(RecordingHoldReleased::Resumed(resumed)) => {
                row.insert("release".to_owned(), json!(RESUMED));
                row.insert("resumed".to_owned(), json!(resumed));
                None
            }
            Ok(RecordingHoldReleased::Gone(shown)) => Some(shown),
            Err(error) => {
                let gone = gone_after_denial(client, alias, id, &error);
                if gone.is_none() {
                    row.insert("release".to_owned(), json!(KEPT));
                    row.insert("outcome".to_owned(), outcome_value(&error.outcome()));
                    if failed.is_none() {
                        failed = Some(error);
                    }
                }
                gone
            }
        };
        if let Some(shown) = gone {
            row.insert("release".to_owned(), json!(ALREADY_GONE));
            if let Some(shown) = shown {
                row.insert("pause_reason".to_owned(), json!(shown));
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
/// `instance.<instance id>.device_group` in `facts` (Workflow #515 INSTANCE-FACTS: the record
/// `config.parameters.instance.<instance id>` of that application, each instance's rows a fact of
/// their own) names the group `named`'s names; `named` alone when its row names none. A snapshot
/// without the record of `named`, or, when `named` names a group, of another application of
/// `status`, is `config_facts_missing` (no application is left out of the device because its
/// record was not read); a record that is no row list, or a group row whose value is no text, is
/// `invalid_fact_snapshot_record`.
pub fn members<'s>(
    status: &'s RuntimeControlPlaneStatus,
    named: &'s RuntimeInstanceStatus,
    facts: &RuntimeFactSnapshot,
) -> Result<Vec<&'s RuntimeInstanceStatus>, Outcome> {
    let Some(group) = device_group(facts, named)? else {
        return Ok(vec![named]);
    };
    let mut members = vec![named];
    for instance in status.instances() {
        if instance.instance_alias() != named.instance_alias()
            && device_group(facts, instance)? == Some(group)
        {
            members.push(instance);
        }
    }
    Ok(members)
}

/// The device group the configuration row of `instance` names in its own record among `facts`,
/// `None` without a row. A snapshot without the record is `config_facts_missing`.
fn device_group<'f>(
    facts: &'f RuntimeFactSnapshot,
    instance: &RuntimeInstanceStatus,
) -> Result<Option<&'f str>, Outcome> {
    let id = id_text(instance);
    let section = config_instance_parameters_fact_key(&id);
    let record = facts
        .records
        .iter()
        .find(|record| record.key == section && record.scope == RuntimeFactScope::Runtime)
        .ok_or_else(|| Outcome::new(ActingctlCode::ConfigFactsMissing))?;
    let FactValue::RecordList(rows) = &record.value else {
        return Err(Outcome::new(SanitizationCode::InvalidFactSnapshotRecord));
    };
    let key =
        actingcommand_runtime_config::instance_key(&id, actingcommand_runtime_config::DEVICE_GROUP);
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
    // Workflow #515 INSTANCE-FACTS: every instance's own record, by their one prefix.
    let prefix = CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX.to_owned();
    let read = runtime_facts::read(client, std::slice::from_ref(&prefix), root)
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

/// The answer's row of a member another party's pause without a deadline holds, borrowed.
fn borrowed(alias: &str, reason: &SchedulingPauseReason) -> Value {
    let mut row = Map::new();
    row.insert("alias".to_owned(), json!(alias));
    row.insert("hold".to_owned(), json!(BORROWED));
    row.insert("pause_reason".to_owned(), json!(reason));
    Value::Object(row)
}

/// The member `alias` held on `client` with the takeover id `id` until its deadline, as a
/// recording's hold holds its instance (`scheduling::pause_tool_hold`). A pause that failed, or
/// that was answered before the member was quiet (`scheduling_hold_not_quiet`), is the refusal,
/// with whether a pause of the takeover may stand on the member after it: not when the Runtime
/// denied it before its gate closed.
fn hold(
    client: &RuntimeClient,
    alias: &str,
    id: &TakeoverId,
) -> Result<SchedulingPauseAnswer, (Refusal, bool)> {
    let paused = scheduling::pause_tool_hold(client, alias, id.reason.clone(), Some(id.deadline))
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

/// The member whose pause failed: the application named, the member, and whether a pause of the
/// takeover may stand on it (its pause was not refused before its gate closed).
struct Failed<'a> {
    named: &'a str,
    member: &'a str,
    may_stand: bool,
}

/// The call undone after the pause of `failed.member` failed (`refusal`): every member in `taken`,
/// and the failed member when a pause may stand on it, released as a hand-back of the takeover
/// `id` releases it (`scheduling::release_hold_where`). The refusal carries `{instance, takeover,
/// member, expires_at_unix_ms, released, kept}`: `released` the members whose pause was resumed
/// again, `kept` each one whose release failed with its outcome (its pause ends at the deadline,
/// or a hand-back given `takeover` releases it sooner).
fn undone(
    client: &RuntimeClient,
    failed: Failed<'_>,
    taken: &[String],
    id: &TakeoverId,
    mut refusal: Refusal,
) -> Refusal {
    let mut released = Vec::new();
    let mut kept = Vec::new();
    let failed_member = failed.may_stand.then_some(failed.member);
    for alias in taken.iter().map(String::as_str).chain(failed_member) {
        match scheduling::release_hold_where(client, alias, |pause| id.holds(pause)) {
            Ok(RecordingHoldReleased::Resumed(_)) => released.push(json!(alias)),
            Ok(RecordingHoldReleased::Gone(_)) => {}
            Err(error) => {
                kept.push(json!({"alias": alias, "outcome": outcome_value(&error.outcome())}));
            }
        }
    }
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(failed.named));
    answer.insert("takeover".to_owned(), json!(id.reason));
    answer.insert("member".to_owned(), json!(failed.member));
    answer.insert("expires_at_unix_ms".to_owned(), json!(id.deadline));
    answer.insert("released".to_owned(), Value::Array(released));
    answer.insert("kept".to_owned(), Value::Array(kept));
    refusal.answer = Some(answer);
    refusal
}

/// After the resume of the pause of the takeover `id` on `alias` failed with `error`: when the
/// Runtime denied it (a refusal before it changed anything) and one status read after it shows
/// that pause no more (it ended at its deadline, a person's pause took its place, another hand
/// lifted it, after the hand-back's read), `Some` with the reason of the pause shown then, or
/// none; `None` when the resume was not denied, that read failed, or the takeover's pause still
/// stands, which the row then reports as kept. Fix round 1: decided by what the status shows, not
/// by the denial's code.
fn gone_after_denial(
    client: &RuntimeClient,
    alias: &str,
    id: &TakeoverId,
    error: &RuntimeClientError,
) -> Option<Option<SchedulingPauseReason>> {
    let denied = error
        .received_receipt()
        .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied);
    if !denied {
        return None;
    }
    match scheduling::instance_pause_shown(client, alias).ok()? {
        Some(pause) if id.holds(&pause) => None,
        shown => Some(shown.map(|pause| pause.pause_reason)),
    }
}

/// An outcome as an answer's value, in the detail `ACTINGCOMMAND_DETAIL` asks for.
fn outcome_value(outcome: &Outcome) -> Value {
    cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(Detail::Full))
}

// Workflow #515 INSTANCE-FACTS: the members of a device are read from each application's own
// configuration fact.
#[cfg(test)]
mod gate_515_instance_facts;
