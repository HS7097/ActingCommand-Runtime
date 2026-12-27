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
//! - **Taking a battle that runs out over** (since 0.12.197; the coordinator's rulings of 12-28): a
//!   member under the Runtime's own pause `takeover.running_out`, which holds the applications of a
//!   takeover handed back while its battle still ran ([`running_out_until`]), is nobody's any more: it
//!   is held as a free member is, the Runtime putting the takeover's hold in that pause's place, and
//!   its row says so (`replaced`). The Runtime looks at that battle no longer. An undo keeps such a
//!   member's hold (`kept`): released, it would be given a task while its battle may still run. A
//!   member the call did not take over, whose status after the undo shows that pause (the Runtime
//!   refused the hold, or put the pause back once the hold did not get its member quiet, or the call
//!   ended before that member), is named in `running_out`, `note` saying it was not taken over.
//! - **Hand back** ([`hand_back()`], in a module of its own): for each member, only a pause with
//!   exactly the takeover id and exactly its deadline is resumed, by the pause the status shows then
//!   (that owner epoch, that revision); a member that shows none, or another pause, is
//!   `already_gone`, which is no failure. A resume the Runtime denies is read again: a member that
//!   shows the takeover's pause no more (it ended, or another hand changed it, after the read) is
//!   `already_gone` too; one that still shows it fails the row. Nothing goes back to a home page.
//!   Since 0.12.197 an application declared realtime is handed over first (`RealtimeControl`
//!   `hand_over`), asked again for a while where the device is held.
//!
//! Realtime S4 (since 0.12.182; the owner's direction that a takeover is normal or realtime, the
//! agent declaring which; the coordinator's rulings of 12-20): a takeover's mode.
//!
//! - **Declared at the takeover** (`takeover --mode`, `normal` by default): a normal takeover sends
//!   nothing more and answers as before with `mode` beside it. A realtime one is refused before
//!   anything is sent when the application named is borrowed (another party's pause without a
//!   deadline holds it, so the takeover has no hold of its own to declare under:
//!   `lab_realtime_hold_borrowed`); otherwise, once every member is held, it sends one
//!   `RealtimeControl` declaring the application realtime under the takeover id, which the Runtime
//!   judges at once ([`declared`]). By the coordinator's rulings of 12-20, whether the declaration
//!   stands is read from the receipt alone: a completed one stands; a failed one that carries the
//!   Runtime's answer (`realtime_not_pressed`, `realtime_unconfirmed`) stands too, the takeover
//!   succeeds and its answer says what fell short, with the receipt's outcome as a warning (the
//!   game may still run); one without an answer (a refusal, any other failure) does not, and every
//!   hold the call made is released as an undo releases it.
//! - **Switched during the takeover** (`takeover mode <instance> --takeover <id> --mode <mode>`,
//!   [`switch`]): one status read and one `RealtimeControl` declaring the mode under the takeover
//!   id, read the same three ways; a declaration that does not stand leaves the mode and the holds
//!   as they were. A normal declaration is not judged.
//! - **A Runtime too old** ([`realtime_served`]): realtime (a realtime takeover, any switch) is
//!   asked only of a Runtime whose program root's manifest declares `runtime-client`
//!   [`REALTIME_REVISION`] or later, the revision that judges it; any other root, or none, is
//!   refused before anything is held or sent (`runtime_operation_unsupported`, operation
//!   `realtime_control`).
//! - The client waits for each receipt as long as its action judges at most (the contract crate's
//!   `realtime_control_receipt_wait`, which the runtime client applies to the request).
//!
//! Realtime S5 (since 0.12.182; the coordinator's rulings of 12-20 on S5): actinglab's presses and
//! its rows `realtime pause|resume|step` find the takeover of an application by its pause
//! ([`TakeoverId::of_pause`]) and read the Runtime's answer as this module does
//! ([`answered_on_failure`], [`realtime_view`]), each request under a holder of its own
//! ([`issued_holder`]). Since 0.12.195 a press that resumes its battle first is asked only of a
//! Runtime that takes it in one request ([`realtime_press_served`]).

use crate::cli_line::{self, Exit};
use crate::codes::ActingctlCode;
use crate::instance_selector::{self, SelectorMiss};
use crate::runtime_facts;
use crate::scheduling::{self, FailedPause, RecordingHoldReleased};
use actingcommand_contract::codes::{ContractLocation, SanitizationCode};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX, FactScalar, FactValue, HolderId, IdentifierIssuer,
    InstancePauseState, MIN_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS, REALTIME_HOLDS_FACT_KEY,
    RealtimeAction, RealtimeControlAnswer, RealtimeJudgement, RealtimeMode,
    RuntimeControlPlaneStatus, RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus,
    RuntimeResult, SchedulingPauseReason, TAKEOVER_RUNNING_OUT_PAUSE_REASON,
    config_instance_parameters_fact_key,
};
use actingcommand_runtime_client::{
    ClientCode, RuntimeClient, RuntimeClientError, SchedulingPauseAnswer,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

mod hand_back;

pub use hand_back::{
    ConnectAgain, HAND_OVER_BUSY_WAIT_MS, HAND_OVER_RETRY_PAUSE_MS, REALTIME_HAND_OVER_REVISION,
    hand_back,
};

/// The two rows.
pub const TAKEOVER: &str = "takeover";
pub const HANDBACK: &str = "handback";
/// Realtime S4: the row that switches a takeover's mode.
pub const TAKEOVER_MODE: &str = "takeover mode";
/// Realtime S4: the `runtime-client` revision from which a Runtime judges a realtime takeover
/// (Realtime S3, 0.12.182): a realtime declaration judged at once, its shortfall answered on a
/// failed receipt. A Runtime of 33 or 34 knows `RealtimeControl` and judges nothing.
pub const REALTIME_REVISION: u64 = 35;
/// Since 0.12.195: the `runtime-client` revision from which a Runtime takes a press in one action
/// (`RealtimeAction::Press`: the battle resumed, the agent's input sent, the battle paused again).
pub const REALTIME_PRESS_REVISION: u64 = 42;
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
/// Since 0.12.197: in the row of a member taken, and of one an undo kept, the reason of the Runtime's
/// own pause the takeover's hold took the place of ([`running_out_until`]).
const REPLACED: &str = "replaced";
/// A member's release in `handback`'s answer: the takeover's pause resumed, no pause of the
/// takeover there any more, or the takeover's pause kept (by a resume that failed, or by a hand-over
/// that did, which releases nothing).
const RESUMED: &str = "resumed";
const ALREADY_GONE: &str = "already_gone";
const KEPT: &str = "kept";
/// Since 0.12.197: a member's release in `handback`'s answer, the Runtime's own pause under which the
/// battle runs out took the hold's place; and in the line of a takeover undone the applications that
/// pause holds as before ([`Undone`]).
const RUNNING_OUT: &str = "running_out";
/// Since 0.12.197: what a failure's line says to the caller in words.
const NOTE: &str = "note";
/// The `note` of a takeover undone beside `running_out`.
const NOTE_NOT_TAKEN_OVER: &str = "the applications in running_out were not taken over: the \
     Runtime's own pause takeover.running_out, under which the battle handed back runs out, holds \
     them as before, until its deadline at the latest. There is nothing of them to hand back; to play \
     that battle, take the application over again.";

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
    pub fn holds(&self, pause: &InstancePauseState) -> bool {
        pause.pause_reason == self.reason && pause.expires_at_unix_ms == Some(self.deadline)
    }

    /// Realtime S5: the takeover whose hold `pause` is: a reason that is a takeover id
    /// ([`Self::parse`]) and exactly that id's deadline; `None` for any other pause.
    pub fn of_pause(pause: &InstancePauseState) -> Option<Self> {
        Self::of_hold(&pause.pause_reason, pause.expires_at_unix_ms)
    }

    /// DECOUPLE B-1 (since 0.12.190): [`Self::of_pause`] of a pause known by its reason and its
    /// deadline alone, as an installer's journal records one: a reason that is a takeover id and
    /// exactly that id's deadline; `None` for any other pause, one without a deadline included.
    pub fn of_hold(
        reason: &SchedulingPauseReason,
        expires_at_unix_ms: Option<u64>,
    ) -> Option<Self> {
        Self::parse(reason.as_str()).filter(|id| Some(id.deadline) == expires_at_unix_ms)
    }

    /// Realtime S5: the takeover id, the reason of every pause the takeover holds, which a
    /// `RealtimeControl` names as its hold.
    pub fn hold_reason(&self) -> &SchedulingPauseReason {
        &self.reason
    }

    /// Realtime S5: the takeover's deadline, in milliseconds of the Runtime's clock.
    pub const fn deadline(&self) -> u64 {
        self.deadline
    }
}

/// Since 0.12.197: the deadline of `pause` where it is the Runtime's own pause under which the battle
/// of a takeover handed back runs out ([`TAKEOVER_RUNNING_OUT_PAUSE_REASON`], which always has one);
/// `None` for any other pause.
pub fn running_out_until(pause: &InstancePauseState) -> Option<u64> {
    pause
        .expires_at_unix_ms
        .filter(|_| pause.pause_reason.as_str() == TAKEOVER_RUNNING_OUT_PAUSE_REASON)
}

/// The pause that stands in a takeover's way on `member`, or that it borrows: its pause, but the
/// Runtime's own of a battle that runs out, whose place a takeover's hold takes.
fn others_pause(member: &RuntimeInstanceStatus) -> Option<&InstancePauseState> {
    member
        .pause()
        .filter(|pause| running_out_until(pause).is_none())
}

/// A member the call held, `replaced` whether its hold took the place of the Runtime's own pause of a
/// battle that runs out.
#[derive(Clone, Copy)]
struct Taken<'a> {
    alias: &'a str,
    replaced: bool,
}

/// `takeover <instance> [--minutes <n>] [--mode <mode>]` on `client`: the application `selector`
/// names and every other member of its device held from the scheduler until one deadline,
/// `minutes` after the status read on the Runtime's clock, under one new takeover id; `root` the
/// install root, whose manifest says how its Runtime's facts are read (`runtime_facts::read`). The
/// answer: `{instance, takeover, expires_at_unix_ms, members, mode}` (the first two `null` when
/// every member was borrowed), each member `{alias, hold, revision?, expires_at_unix_ms?,
/// replaced?, pause_reason?}`. Realtime S4: `mode` `normal` sends nothing more; `realtime` (the
/// caller has held the Runtime's revision to [`realtime_served`]) is refused before anything is
/// sent when the application named is borrowed, and otherwise is declared once every member is
/// held ([`declared`]): the answer then carries `realtime` too, and `warnings` when its judgement
/// fell short.
pub fn take(
    client: &RuntimeClient,
    selector: &str,
    minutes: u64,
    mode: RealtimeMode,
    root: Option<&Path>,
) -> Result<Map<String, Value>, Refusal> {
    let status = client.status().map_err(|error| Refusal::runtime(&error))?;
    let named = select(&status, selector)?;
    let facts = facts_of(client, &[CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX], root)?;
    let members = members_in(&status, named, &facts)?;
    // A pause with a deadline would end in the middle of the takeover, and no takeover renews
    // another, the same agent's earlier one included: nothing is held, nothing is sent. The
    // Runtime's own pause of a battle that runs out is no party's: the takeover takes its place.
    for member in &members {
        if let Some(pause) = others_pause(member)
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
    // Realtime S4: a realtime declaration names the takeover's own hold on the application named;
    // a borrowed one is no such hold (the whole device borrowed among them), so nothing is held
    // and nothing sent. The request's holder is issued before anything is held.
    let holder = match mode {
        RealtimeMode::Normal => None,
        RealtimeMode::Realtime => {
            if let Some(pause) = others_pause(named) {
                return Err(Refusal::of(
                    Outcome::new(ActingctlCode::LabRealtimeHoldBorrowed)
                        .alias(named.instance_alias())
                        .pause_reason(pause.pause_reason.as_str()),
                    "another party's pause without a deadline holds the application: a takeover \
                     borrows it and holds nothing of its own to declare realtime under; have that \
                     pause resumed, or take the application over in normal mode",
                ));
            }
            Some(issued_holder()?)
        }
    };
    let deadline = runtime_now(&status)?.saturating_add(minutes.saturating_mul(MINUTE_MS));
    let id = TakeoverId::until(deadline)?;
    let mut rows = Vec::new();
    let mut taken = Vec::new();
    for member in &members {
        let alias = member.instance_alias();
        match others_pause(member) {
            Some(pause) => rows.push(borrowed(alias, &pause.pause_reason)),
            None => {
                let member = Taken {
                    alias,
                    replaced: member.pause().is_some(),
                };
                let paused = hold(client, alias, &id).map_err(|(refusal, may_stand)| {
                    let failed = Failed {
                        named: named.instance_alias(),
                        member,
                        may_stand,
                    };
                    undone(client, failed, &members, &taken, &id, refusal)
                })?;
                taken.push(member);
                rows.push(taken_now(member, &paused.result, deadline));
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
    match holder {
        None => {
            answer.insert(MODE.to_owned(), json!(RealtimeMode::Normal));
            Ok(answer)
        }
        Some(holder) => {
            let holding = Held {
                alias: named.instance_alias(),
                id: &id,
                device: &members,
                taken: &taken,
            };
            declared(client, holding, holder, answer)
        }
    }
}

/// Realtime S4: the members of an answer that say a takeover's mode.
const MODE: &str = "mode";
const REALTIME: &str = "realtime";
const WARNINGS: &str = "warnings";

/// Realtime S4: what a realtime takeover holds when it declares its mode: the application named,
/// the takeover id, the members of the device as the call's first status showed them and every one
/// the call held.
struct Held<'a> {
    alias: &'a str,
    id: &'a TakeoverId,
    device: &'a [&'a RuntimeInstanceStatus],
    taken: &'a [Taken<'a>],
}

/// Realtime S4: the application `held.alias`, every member held, declared realtime under the
/// takeover id (`RealtimeControl`, `holder` the request's own lease holder), which the Runtime
/// judges at once. The coordinator's rulings of 12-20 (whether the declaration stands is read from
/// the receipt alone):
/// - completed: `answer` with `mode` and `realtime` (the declaration and its judgement);
/// - failed with the Runtime's answer on the receipt (`realtime_not_pressed`,
///   `realtime_unconfirmed`): the declaration stands and so does the takeover, `answer` with `mode`,
///   `realtime` saying what fell short and `warnings` holding the receipt's outcome (the game may
///   still run); no hold is released;
/// - failed without an answer (refused, or any other failure): the declaration does not stand;
///   every member held is released as an undo releases it ([`declaration_undone`]) and the call
///   fails with that failure.
fn declared(
    client: &RuntimeClient,
    held: Held<'_>,
    holder: HolderId,
    mut answer: Map<String, Value>,
) -> Result<Map<String, Value>, Refusal> {
    let action = RealtimeAction::Declare {
        mode: RealtimeMode::Realtime,
    };
    match client.realtime_control(held.alias, holder, held.id.reason.clone(), action) {
        Ok(stands) => {
            write_mode(&mut answer, &stands);
            Ok(answer)
        }
        Err(error) => match answered_on_failure(&error, held.alias) {
            Some(stands) => {
                write_mode(&mut answer, stands);
                answer.insert(
                    WARNINGS.to_owned(),
                    Value::Array(vec![cli_line::warning(&error.outcome())]),
                );
                Ok(answer)
            }
            None => Err(declaration_undone(client, &held, Refusal::runtime(&error))),
        },
    }
}

/// `takeover mode <instance> --takeover <id> --mode <mode>` on `client` (Realtime S4): the
/// application `selector` names, after one status read, declared `mode` under the takeover `id`
/// (`RealtimeControl`); the caller has held the Runtime's revision to [`realtime_served`]. A
/// realtime declaration is judged at once and read as [`declared`] reads it: completed or failed
/// with the Runtime's answer, the answer `{instance, takeover, mode, realtime}` (and `warnings`
/// when its judgement fell short); failed without one, the call fails with that failure and the
/// mode and every hold stay as they were. A normal declaration is not judged: `{instance,
/// takeover, mode}`. A takeover id that is not the application's hold is the Runtime's refusal
/// (`realtime_hold_missing`).
pub fn switch(
    client: &RuntimeClient,
    selector: &str,
    id: &TakeoverId,
    mode: RealtimeMode,
) -> Result<Map<String, Value>, Refusal> {
    let holder = issued_holder()?;
    let status = client.status().map_err(|error| Refusal::runtime(&error))?;
    let alias = select(&status, selector)?.instance_alias();
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(alias));
    answer.insert("takeover".to_owned(), json!(id.reason));
    match client.realtime_control(
        alias,
        holder,
        id.reason.clone(),
        RealtimeAction::Declare { mode },
    ) {
        Ok(stands) => {
            write_mode(&mut answer, &stands);
            Ok(answer)
        }
        Err(error) => match answered_on_failure(&error, alias) {
            Some(stands) => {
                write_mode(&mut answer, stands);
                answer.insert(
                    WARNINGS.to_owned(),
                    Value::Array(vec![cli_line::warning(&error.outcome())]),
                );
                Ok(answer)
            }
            None => Err(Refusal::runtime(&error)),
        },
    }
}

/// Realtime S4: the Runtime's answer that a failed `RealtimeControl` of `alias` carries on its
/// receipt (a judgement that fell short), when it carries one: the coordinator's rulings of 12-20
/// read a declaration as standing exactly then. Realtime S5: the Lab's presses and realtime rows
/// read a judgement that fell short so too.
pub fn answered_on_failure<'e>(
    error: &'e RuntimeClientError,
    alias: &str,
) -> Option<&'e RealtimeControlAnswer> {
    match error.received_receipt()?.result()? {
        RuntimeResult::RealtimeControlled { answer } if answer.instance_alias == alias => {
            Some(answer.as_ref())
        }
        _ => None,
    }
}

/// The members of a row of `host.realtime_holds` the Lab reads (`contracts/runtime-fact-store.md`).
const ROW_ALIAS: &str = "instance_alias";
const ROW_HOLD_REASON: &str = "hold_reason";
const ROW_HOLD_DUE: &str = "hold_due_unix_ms";
const ROW_MODE: &str = "mode";

/// Realtime S5: whether `snapshot` holds a row of `host.realtime_holds` declaring the application
/// `instance` realtime under the takeover `id` (its reason and its deadline both).
pub fn declared_realtime(snapshot: &RuntimeFactSnapshot, instance: &str, id: &TakeoverId) -> bool {
    snapshot
        .records
        .iter()
        .filter(|record| {
            record.key == REALTIME_HOLDS_FACT_KEY && record.scope == RuntimeFactScope::Runtime
        })
        .any(|record| match &record.value {
            FactValue::RecordList(rows) => rows.iter().any(|row| {
                row_text(row, ROW_ALIAS) == Some(instance)
                    && row_text(row, ROW_HOLD_REASON) == Some(id.reason.as_str())
                    && matches!(
                        row.get(ROW_HOLD_DUE),
                        Some(FactScalar::TimestampMs(due)) if *due == id.deadline
                    )
                    && row_text(row, ROW_MODE) == Some(RealtimeMode::Realtime.as_str())
            }),
            _ => false,
        })
}

/// The text of the member `member` of a fact's row, when it is one.
fn row_text<'r>(row: &'r BTreeMap<String, FactScalar>, member: &str) -> Option<&'r str> {
    match row.get(member) {
        Some(FactScalar::String(value)) => Some(value.as_str()),
        _ => None,
    }
}

/// Realtime S4: the mode the Runtime answered, into `answer` (`mode`), and for a realtime one what
/// it declares and judged (`realtime`).
fn write_mode(answer: &mut Map<String, Value>, stands: &RealtimeControlAnswer) {
    answer.insert(MODE.to_owned(), json!(stands.mode));
    if let Some(realtime) = realtime_view(stands) {
        answer.insert(REALTIME.to_owned(), realtime);
    }
}

/// Realtime S4: the `realtime` member of an answer, `None` when the Runtime answered neither a
/// declaration nor a judgement: `{game, server, package_id, sets}` of the declaration (each set
/// `{id, operable_while_paused, resume_lead_ms}`) and `judgement`, what the Runtime saw and
/// pressed when it declared (`judgement_view`). Realtime S5: the same member of a press's
/// answer and of the realtime rows', and for a step `resumed` (its resume's judgement, the same
/// shape) and `ran_ms` beside `judgement`; an answer without them (every declaration's) is
/// answered as before. Since 0.12.195 a press in one action's the same way; what became of its
/// input (`agent_press`) is not in this member: the press's answer holds it beside it.
pub fn realtime_view(stands: &RealtimeControlAnswer) -> Option<Value> {
    let mut realtime = Map::new();
    if let Some(declaration) = &stands.declaration {
        realtime.insert("game".to_owned(), json!(declaration.game));
        realtime.insert("server".to_owned(), json!(declaration.server));
        realtime.insert("package_id".to_owned(), json!(declaration.package_id));
        realtime.insert("sets".to_owned(), json!(declaration.sets));
    }
    if let Some(judgement) = &stands.judgement {
        realtime.insert("judgement".to_owned(), judgement_view(judgement));
    }
    if let Some(resumed) = &stands.resumed {
        realtime.insert("resumed".to_owned(), judgement_view(resumed));
    }
    if let Some(ran_ms) = stands.ran_ms {
        realtime.insert("ran_ms".to_owned(), json!(ran_ms));
    }
    (!realtime.is_empty()).then_some(Value::Object(realtime))
}

/// Realtime S4: a judgement as the takeover answers it, without its frames: `press`, `verdict` or
/// `shortfall` (`{kind: not_pressed, evidence, limit?}` or `{kind: unconfirmed, limit?}`), `set_id`
/// and `operable_while_paused` where a set decided it, `presses`, `waited_ms`, `captures` and
/// `pages`, the pages its last frame showed. The frames stay in the request's terminal record.
fn judgement_view(judgement: &RealtimeJudgement) -> Value {
    let mut judged = Map::new();
    judged.insert("press".to_owned(), json!(judgement.press));
    if let Some(verdict) = judgement.verdict {
        judged.insert("verdict".to_owned(), json!(verdict));
    }
    if let Some(shortfall) = judgement.shortfall {
        judged.insert("shortfall".to_owned(), json!(shortfall));
    }
    if let Some(set_id) = &judgement.set_id {
        judged.insert("set_id".to_owned(), json!(set_id));
    }
    if let Some(operable) = judgement.operable_while_paused {
        judged.insert("operable_while_paused".to_owned(), json!(operable));
    }
    judged.insert("presses".to_owned(), json!(judgement.presses));
    judged.insert("waited_ms".to_owned(), json!(judgement.waited_ms));
    judged.insert("captures".to_owned(), json!(judgement.captures));
    let pages = judgement
        .frames
        .last()
        .map(|frame| frame.pages.clone())
        .unwrap_or_default();
    judged.insert("pages".to_owned(), json!(pages));
    Value::Object(judged)
}

/// Realtime S4: a lease holder of this process for one `RealtimeControl`, whose judgement takes a
/// lease of its own; issued before anything is held or sent. Realtime S5: the Lab's presses and
/// realtime rows issue theirs so too.
pub fn issued_holder() -> Result<HolderId, Refusal> {
    IdentifierIssuer::new()
        .and_then(|issuer| issuer.mint_holder_id())
        .map(|issued| *issued.transport())
        .map_err(|error| {
            Refusal::of(
                Outcome::new(error.code()),
                "no lease holder could be issued for the realtime request",
            )
        })
}

/// Realtime S4: the mode `word` names, `normal` or `realtime`; `None` for any other word.
pub fn mode_named(word: &str) -> Option<RealtimeMode> {
    [RealtimeMode::Normal, RealtimeMode::Realtime]
        .into_iter()
        .find(|mode| mode.as_str() == word)
}

/// Realtime S4 (design 7.2, point 5): whether the Runtime of the install root `root` judges a
/// realtime takeover: its `runtime\BUILD-MANIFEST.json` declares `runtime-client`
/// [`REALTIME_REVISION`] or later (`runtime_facts::runtime_client_max`, the Runtime itself carrying
/// no revision a client could read). Any other root is refused before anything is held or sent:
/// `runtime_operation_unsupported` with the operation `realtime_control`, caused by
/// `install_root_unresolved` without a root and by `install_build_manifest_unreadable` (the
/// manifest, caused by the read's failure) when the manifest cannot be read; a manifest that
/// declares less, or no manifest that declares any, is the refusal alone.
pub fn realtime_served(root: Option<&Path>) -> Result<(), Refusal> {
    served_from(
        root,
        REALTIME_REVISION,
        "the install root's Runtime does not declare runtime-client 35 or later, which judges a \
         realtime takeover: update the Runtime, or take the application over in normal mode",
    )
}

/// Since 0.12.195: whether the Runtime of the install root `root` takes a press in one action: its
/// manifest declares `runtime-client` [`REALTIME_PRESS_REVISION`] or later. Any other root is
/// refused as [`realtime_served`] refuses one, before anything is sent: the three steps are never
/// put together of several requests for it.
pub fn realtime_press_served(root: Option<&Path>) -> Result<(), Refusal> {
    served_from(
        root,
        REALTIME_PRESS_REVISION,
        "the installed Runtime's version does not support resume_first: it does not declare \
         runtime-client 42 or later, which resumes the battle, sends the press and pauses it again \
         in one request; update the Runtime, or press without resume_first",
    )
}

/// Whether the manifest of the install root `root` declares `runtime-client` `revision` or later;
/// else the refusal [`realtime_served`] describes, with `text`.
fn served_from(root: Option<&Path>, revision: u64, text: &str) -> Result<(), Refusal> {
    let unsupported = || {
        Outcome::new(ClientCode::RuntimeOperationUnsupported)
            .operation(ContractLocation::RealtimeControl.location())
    };
    let Some(root) = root else {
        return Err(Refusal::of(
            unsupported().caused_by(Outcome::new(ActingctlCode::InstallRootUnresolved)),
            text,
        ));
    };
    match runtime_facts::runtime_client_max(root) {
        Ok(Some(max)) if max >= revision => Ok(()),
        Ok(_) => Err(Refusal::of(unsupported(), text)),
        Err(cause) => Err(Refusal::of(
            unsupported().caused_by(
                Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                    .path(runtime_facts::manifest_of(root))
                    .caused_by(cause),
            ),
            text,
        )),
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

/// The Runtime's own facts whose key starts with one of `keys`, read once on `client` the way the
/// Runtime of the install root `root` allows (Workflow #515 INSTANCE-FACTS: every instance's own
/// record, by their one prefix).
fn facts_of(
    client: &RuntimeClient,
    keys: &[&str],
    root: Option<&Path>,
) -> Result<RuntimeFactSnapshot, Refusal> {
    runtime_facts::read(client, keys, root)
        .map(|read| read.snapshot)
        .map_err(|error| Refusal::runtime(&error))
}

/// [`members`] of the device of `named` by `facts`, or the row's refusal.
fn members_in<'s>(
    status: &'s RuntimeControlPlaneStatus,
    named: &'s RuntimeInstanceStatus,
    facts: &RuntimeFactSnapshot,
) -> Result<Vec<&'s RuntimeInstanceStatus>, Refusal> {
    members(status, named, facts).map_err(|outcome| {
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
fn taken_now(member: Taken<'_>, paused: &RuntimeResult, deadline: u64) -> Value {
    let mut row = Map::new();
    row.insert("alias".to_owned(), json!(member.alias));
    row.insert("hold".to_owned(), json!(TAKEN));
    if let RuntimeResult::SchedulingPaused { revision, .. } = paused {
        row.insert("revision".to_owned(), json!(revision));
    }
    row.insert("expires_at_unix_ms".to_owned(), json!(deadline));
    if member.replaced {
        row.insert(
            REPLACED.to_owned(),
            json!(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
        );
    }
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
    member: Taken<'a>,
    may_stand: bool,
}

/// The call undone after the pause of `failed.member` failed (`refusal`): every member in `taken`,
/// and the failed member when a pause may stand on it, released as a hand-back of the takeover
/// `id` releases it (`scheduling::release_hold_where`). The refusal carries `{instance, takeover,
/// member, expires_at_unix_ms, released, kept, running_out?, note?}`: `released` the members whose
/// pause was resumed again, `kept` each one whose release failed with its outcome, or whose hold took
/// the place of the pause of a battle that runs out (its pause ends at the deadline, or a hand-back
/// given `takeover` releases it sooner), and what of `device` that pause still holds ([`Undone`]).
fn undone(
    client: &RuntimeClient,
    failed: Failed<'_>,
    device: &[&RuntimeInstanceStatus],
    taken: &[Taken<'_>],
    id: &TakeoverId,
    mut refusal: Refusal,
) -> Refusal {
    let failed_member = failed.may_stand.then_some(failed.member);
    let held = taken.iter().copied().chain(failed_member);
    let undone = Undone::of(client, device, held, id);
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(failed.named));
    answer.insert("takeover".to_owned(), json!(id.reason));
    answer.insert("member".to_owned(), json!(failed.member.alias));
    answer.insert("expires_at_unix_ms".to_owned(), json!(id.deadline));
    undone.write(&mut answer);
    refusal.answer = Some(answer);
    refusal
}

/// Realtime S4: the call undone after its realtime declaration did not stand (`refusal`, the
/// declaration's failure: the coordinator's rulings of 12-20, a failed receipt without the
/// Runtime's answer), every member held by it released as [`undone`] releases them. The refusal
/// carries `{instance, takeover, expires_at_unix_ms, released, kept, running_out?, note?}`, as an
/// undo's but `member`: no member failed to be held.
fn declaration_undone(client: &RuntimeClient, held: &Held<'_>, mut refusal: Refusal) -> Refusal {
    let undone = Undone::of(client, held.device, held.taken.iter().copied(), held.id);
    let mut answer = Map::new();
    answer.insert("instance".to_owned(), json!(held.alias));
    answer.insert("takeover".to_owned(), json!(held.id.reason));
    answer.insert("expires_at_unix_ms".to_owned(), json!(held.id.deadline));
    undone.write(&mut answer);
    refusal.answer = Some(answer);
    refusal
}

/// What an undo of a takeover came to, a row for each member.
#[derive(Default)]
struct Undone {
    /// The members whose pause was resumed.
    released: Vec<Value>,
    /// `{alias, outcome}` of each member whose release failed (its pause ends at the deadline, or a
    /// hand-back given the takeover id releases it sooner), and `{alias, replaced}` of each whose hold
    /// took the place of the pause of a battle that runs out.
    kept: Vec<Value>,
    /// `{alias, expires_at_unix_ms}` of each member of the device that pause of the Runtime's holds
    /// as before: it was not taken over.
    running_out: Vec<Value>,
}

impl Undone {
    /// Each member of `held` that was free released as a hand-back of the takeover `id` releases it
    /// (`scheduling::release_hold_where`), one after another; one that shows the takeover's pause no
    /// more is in no row. Since 0.12.197 a member whose hold took the place of the pause of a battle
    /// that runs out is not released: the Lab cannot put that pause back, and without one it would be
    /// given a task while its battle may still run. Where the call's first status showed that pause on
    /// a member of `device`, one status read after the releases says what each such member shows now:
    /// the takeover's hold (`kept`), that pause (`running_out`: the hold was refused, or did not get
    /// its member quiet and the Runtime put the pause back, or the call never came to the member), or
    /// neither (no row). Where it cannot be read, those of `held` are `kept` with its outcome.
    fn of<'a>(
        client: &RuntimeClient,
        device: &[&RuntimeInstanceStatus],
        held: impl Iterator<Item = Taken<'a>>,
        id: &TakeoverId,
    ) -> Self {
        let mut undone = Self::default();
        let (replaced, free): (Vec<_>, Vec<_>) = held.partition(|member| member.replaced);
        for Taken { alias, .. } in free {
            match scheduling::release_hold_where(client, alias, |pause| id.holds(pause)) {
                Ok(RecordingHoldReleased::Resumed(_)) => undone.released.push(json!(alias)),
                Ok(RecordingHoldReleased::Gone(_)) => {}
                Err(error) => undone.kept.push(unreleased(alias, &error)),
            }
        }
        let ran_out = device
            .iter()
            .filter(|member| member.pause().and_then(running_out_until).is_some())
            .map(|member| member.instance_alias())
            .collect::<Vec<_>>();
        if ran_out.is_empty() {
            return undone;
        }
        let now = match client.status() {
            Ok(now) => now,
            Err(error) => {
                let unread = replaced.iter();
                undone
                    .kept
                    .extend(unread.map(|member| unreleased(member.alias, &error)));
                return undone;
            }
        };
        for alias in ran_out {
            let Some(pause) = scheduling::instance_pause(&now, alias) else {
                continue;
            };
            if id.holds(pause) {
                undone.kept.push(json!({
                    "alias": alias,
                    "replaced": TAKEOVER_RUNNING_OUT_PAUSE_REASON,
                }));
            } else if let Some(deadline) = running_out_until(pause) {
                undone.running_out.push(json!({
                    "alias": alias,
                    "expires_at_unix_ms": deadline,
                }));
            }
        }
        undone
    }

    /// The undo's members of the failure's line: `released` and `kept`, and, only where the pause of a
    /// battle that runs out still holds a member, `running_out` and `note`.
    fn write(self, answer: &mut Map<String, Value>) {
        answer.insert("released".to_owned(), Value::Array(self.released));
        answer.insert("kept".to_owned(), Value::Array(self.kept));
        if !self.running_out.is_empty() {
            answer.insert(RUNNING_OUT.to_owned(), Value::Array(self.running_out));
            answer.insert(NOTE.to_owned(), json!(NOTE_NOT_TAKEN_OVER));
        }
    }
}

/// The row of a member whose hold was not released, or not read again, for `error`.
fn unreleased(alias: &str, error: &RuntimeClientError) -> Value {
    json!({"alias": alias, "outcome": outcome_value(&error.outcome())})
}

/// An outcome as an answer's value, in the detail `ACTINGCOMMAND_DETAIL` asks for.
fn outcome_value(outcome: &Outcome) -> Value {
    cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(Detail::Full))
}

// Workflow #515 INSTANCE-FACTS: the members of a device are read from each application's own
// configuration fact.
#[cfg(test)]
mod gate_515_instance_facts;
