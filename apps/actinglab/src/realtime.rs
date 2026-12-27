// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S5 (since 0.12.182; the owner's direction that a takeover is normal or realtime and
//! that a realtime one pauses the game after every press; the coordinator's rulings of 12-20 on
//! S5; `contracts/lab-two-entries.md` §9.3, "Taking an application over"): what the Lab does under
//! a takeover declared realtime (Realtime S4, `lab_ops::takeover`), the Runtime judging, pressing
//! the pause and confirming it (Realtime S3).
//!
//! - **After a press** (`tap`, `swipe`, `long-tap` without `--record`, and `key`): the one status
//!   read a plain press makes first ([`Seen::of_status`]) shows whether its application's pause is
//!   a takeover's. Once the press answered, and only then, one `RealtimeControl` asks under that
//!   takeover id what follows the press ([`judged_after`]): a normal takeover is answered at once
//!   and the press's answer is byte for byte as before; a realtime one is judged and the answer
//!   gains `realtime` and a `look` ([`answer_after_press`]). No takeover, and a press that was not
//!   sent, send nothing more. Fix round (the coordinator's rulings of 12-20 on S5, items 10 and
//!   12): `do --capture` (without `--dry-run` and `--record`) and every key are presses too; one
//!   that makes no status read of its own makes one before it ([`press_seen`]), which is all a
//!   press not under a takeover adds; and where the install root's Runtime judges no realtime
//!   takeover (`runtime-client` below 35) a press reads and asks nothing more and answers as
//!   before. A status read that failed adds the warning `lab_realtime_status_unread`; a refusal
//!   after which one status read shows the takeover's hold gone adds the refusal as a warning. A
//!   judgement that fell short, and one that got no answer, fail the row (exit 1), the press's
//!   answer in `details.press`: it was sent, never send it again. Second fix round (item 14): a
//!   press that failed after its input went out, or may have ([`may_have_been_sent`],
//!   [`lab_operation_may_have_run`]), is judged all the same and keeps its failure, its details
//!   gaining `realtime`, `look` and, for a judgement that fell short or got no answer,
//!   `realtime_outcome`; one surely not sent asks nothing.
//! - **The timings of a look taken until still** (`--after-ms`, `--interval-ms`, `--still-ms`,
//!   `--still-max-ms`, a press's with `--look`) conflict with a realtime takeover: only a press
//!   that gives one, under a takeover, reads its application's realtime fact once more before
//!   anything is sent ([`refuse_settle_timings`]), and a realtime one is refused `conflicting`.
//! - **The rows** `realtime pause`, `realtime resume` and `realtime step --ms <n>` ([`run_realtime`]):
//!   the takeover id is the application's pause's, from one status read; each sends one
//!   `RealtimeControl` (`after_press`, `resume`, `step`) and answers `{instance, realtime, look}`,
//!   failing as a press fails; `realtime pause` under a normal takeover fails with
//!   `realtime_not_declared`, as the Runtime fails the other two there (fix round, item 11). A
//!   Runtime too old is refused before anything is read or sent (`takeover::realtime_served`).
//! - **The look** ([`LookPorts`]): made from the last frame the judgement read (`look::frame_look`:
//!   the look's image, file and pruning) where the battle is paused, taken until still from there on
//!   where the judgement found no battle (`look::settled_look`). Its image goes beside the line
//!   (the MCP server attaches it), never into it, the ledger or an export.
//! - **A press that resumes its battle first** (since 0.12.195; the owner's direction that resuming a
//!   paused battle, the agent's press and pausing again are one action; the coordinator's rulings of
//!   12-27 on it): `tap`, `swipe`, `long-tap` and `key` with `--resume-first`, and `--run-ms` (0 to
//!   10000, default 0: how long the battle runs on after the press) only beside it ([`ResumeFirst`],
//!   checked before anything is read). It is the Runtime's one `RealtimeControl` `press`, sent once,
//!   never three requests of this side's ([`press_resumed`]): only a Runtime declaring
//!   `runtime-client` 42 takes it (`takeover::realtime_press_served`), and only an application whose
//!   takeover is declared realtime, which one status read and one read of its realtime fact show
//!   first; none is `lab_realtime_takeover_missing`, a normal one `realtime_not_declared`, nothing
//!   sent. The answer is `{status, instance, action, run_ms, agent_press, resend, realtime, look}`:
//!   `agent_press` the Runtime's own word of the input (`sent`, `not_sent`, `uncertain`), `resend`
//!   whether it may be sent again (`never`, `allowed`, `look_first`). Only a press that was sent is a
//!   success. One the Runtime did not send because the screen was no running battle when its turn
//!   came fails the row (exit 1) with `lab_realtime_press_not_sent`, whose `realtime_screen` says how
//!   to send it ([`press_not_sent`]); one that fell short fails it with the receipt's outcome; each
//!   with those members in its details. Where the battle may run on with no pause judged (the input
//!   failed at its device, say, which ends the lease), one `after_press` follows and its judgement
//!   takes the pause's place in `realtime`.
//! - **Not here**: a hand-back resumes nothing.

use crate::commands::device_commands::input_not_submitted;
use crate::flag_args::reads::{FlagReads, ReadPart};
use crate::look::{self, LookPins, LookRequest};
use crate::runtime_capture_backend::RuntimeCaptureEndpoint;
use crate::{
    CliError, CliOutcome, ErrorKind, FlagArgs, GlobalOptions, read_user_config,
    resolve_instance_id, runtime_state_root,
};
use actingcommand_artifact_store::read_projected_verified;
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    EffectDisposition, FactScalar, FactValue, InputAction, MAX_REALTIME_STEP_MS,
    REALTIME_HOLDS_FACT_KEY, ReadonlyObservation, RealtimeAction, RealtimeAgentPress,
    RealtimeControlAnswer, RealtimeJudgement, RealtimeMode, RealtimeVerdict,
    RuntimeControlPlaneStatus, RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus,
    RuntimeReceiptState,
};
use actingcommand_lab_ops::cli_line;
use actingcommand_lab_ops::codes::{ActingctlCode, RealtimeScreen};
use actingcommand_lab_ops::runtime_facts;
use actingcommand_lab_ops::scheduling;
use actingcommand_lab_ops::takeover::{self, Refusal, TakeoverId};
use actingcommand_runtime_client::{
    ClientCode, RuntimeClient, RuntimeClientError, RuntimeClientErrorClass,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The three rows, by their words.
const PAUSE_ROW: &str = "realtime pause";
const RESUME_ROW: &str = "realtime resume";
const STEP_ROW: &str = "realtime step";
/// `realtime step`'s one flag: how long the battle runs, in milliseconds.
const MS: &str = "--ms";
const MS_ARGUMENT: &str = "ms";
/// Since 0.12.195, of `tap`, `swipe`, `long-tap` and `key`: the switch that resumes the battle before
/// the press and pauses it again after it, and beside it alone how long the battle runs on after the
/// press, in milliseconds (0 to `MAX_REALTIME_STEP_MS`, default 0).
pub(crate) const RESUME_FIRST: &str = "--resume-first";
pub(crate) const RUN_MS: &str = "--run-ms";
const RESUME_FIRST_ARGUMENT: &str = "resume_first";
const RUN_MS_ARGUMENT: &str = "run_ms";
/// Why `--run-ms` is refused without `--resume-first`.
const RESUME_FIRST_ONLY: &str = "resume_first_only";

/// The read list of `realtime pause`: no flag of its own (its instance is actinglab's global
/// `--instance`), no positional.
pub(crate) const REALTIME_PAUSE_READS: FlagReads = FlagReads {
    row: PAUSE_ROW,
    parts: &[],
    positionals: &[],
};

/// The read list of `realtime resume`, as `realtime pause`'s.
pub(crate) const REALTIME_RESUME_READS: FlagReads = FlagReads {
    row: RESUME_ROW,
    parts: &[],
    positionals: &[],
};

/// The read list of `realtime step`: `--ms`, no positional.
pub(crate) const REALTIME_STEP_READS: FlagReads = FlagReads {
    row: STEP_ROW,
    parts: &[&ReadPart {
        options: &[MS],
        switches: &[],
        refused: &[],
    }],
    positionals: &[],
};

/// The members of an answer, or of a failure's details, this module writes.
const REALTIME: &str = "realtime";
const LOOK: &str = "look";
const PRESS: &str = "press";
const PRESS_SENT: &str = "press_sent";
const REQUEST_SENT: &str = "request_sent";
const RESULT_UNKNOWN: &str = "result_unknown";
const OUTCOME: &str = "outcome";
const WARNINGS: &str = "warnings";
const INSTANCE: &str = "instance";
/// The coordinator's rulings of 12-20 on S5, item 14: a failed press's judgement's own outcome,
/// beside `realtime`; and where details that are no object move.
const REALTIME_OUTCOME: &str = "realtime_outcome";
const DETAILS: &str = "details";
/// Since 0.12.195, of a press with `--resume-first`: that it was sent (a success's), its words,
/// what the Runtime says became of it, and whether it may be sent again: never (it was sent),
/// allowed (nothing of it was sent), or only after a look at the screen (it may have been sent).
const STATUS: &str = "status";
const ACTION: &str = "action";
const AGENT_PRESS: &str = "agent_press";
const RESEND: &str = "resend";
const RESEND_NEVER: &str = "never";
const RESEND_ALLOWED: &str = "allowed";
const RESEND_LOOK_FIRST: &str = "look_first";

/// The flags of a press's look that time a screen taken until still, each with its argument's
/// name: they conflict with a realtime takeover (the coordinator's rulings of 12-20 on S5, item 4).
const SETTLE_TIMINGS: [(&str, &str); 4] = [
    ("--after-ms", "after_ms"),
    ("--interval-ms", "interval_ms"),
    ("--still-ms", "still_ms"),
    ("--still-max-ms", "still_max_ms"),
];

/// The members of a row of `host.realtime_holds` this module reads
/// (`contracts/runtime-fact-store.md`).
const ROW_ALIAS: &str = "instance_alias";
const ROW_HOLD_REASON: &str = "hold_reason";
const ROW_HOLD_DUE: &str = "hold_due_unix_ms";
const ROW_MODE: &str = "mode";

/// Where a plain press, or a realtime row, goes: its instance and the Runtime's state root,
/// resolved before anything is read or sent.
#[derive(Debug, Clone)]
pub(crate) struct PressPlace {
    pub(crate) instance: String,
    pub(crate) state_root: PathBuf,
}

/// What the one status read before a plain press showed of its application.
#[derive(Debug)]
pub(crate) enum Seen {
    /// No status read was made for the press yet: its input is sent on no frame on any instance (a
    /// key other than back), or it is `do --capture`, whose Runtime request reads none.
    /// [`press_seen`] makes one for it.
    NotRead,
    /// The coordinator's rulings of 12-20 on S5, item 12: the install root's Runtime judges no
    /// realtime takeover (its manifest declares `runtime-client` below 35, or cannot be read, or
    /// there is no root), so nothing is asked after the press and its answer is as before.
    NotServed,
    /// The status read failed (its failure): whether the application is under a realtime
    /// takeover is not known.
    Unread(Outcome),
    /// The application's pause is no takeover's, or it has none (or the status lists no such
    /// application).
    Free,
    /// The application's pause is a takeover's ([`TakeoverId::of_pause`]).
    TakenOver(TakeoverId),
}

impl Seen {
    /// What `status` shows of the application `instance`.
    pub(crate) fn of_status(status: &RuntimeControlPlaneStatus, instance: &str) -> Self {
        status
            .instances()
            .iter()
            .find(|row| row.instance_alias() == instance)
            .and_then(RuntimeInstanceStatus::pause)
            .and_then(TakeoverId::of_pause)
            .map_or(Self::Free, Self::TakenOver)
    }
}

/// The install root this program runs from (`cli_module::place::program_root`), whose manifest
/// says whether its Runtime judges a realtime takeover; `None` outside any installed root.
pub(crate) fn program_root() -> Option<PathBuf> {
    crate::cli_module::place::program_root().ok()
}

/// The coordinator's rulings of 12-20 on S5, items 10 and 12: what a press on `place` asks after
/// it, from what its own status read showed (`seen`). Where the Runtime of the install root `root`
/// judges no realtime takeover (`takeover::realtime_served`: `runtime-client` below 35, a manifest
/// that cannot be read, no root) [`Seen::NotServed`], nothing read; else `seen`, and for a press
/// that made no status read of its own ([`Seen::NotRead`]: a key other than back, `do --capture`)
/// one status read now, before the press, on a connection of its own (a read that records nothing):
/// the exception item 10 makes to "nothing more is read", so that no press of a realtime takeover
/// goes without its pause.
pub(crate) fn press_seen(place: &PressPlace, root: Option<&Path>, seen: Seen) -> Seen {
    if takeover::realtime_served(root).is_err() {
        return Seen::NotServed;
    }
    match seen {
        Seen::NotRead => status_seen(place),
        seen => seen,
    }
}

/// One status read of the Runtime of `place` and what it shows of the application; its failure
/// as [`Seen::Unread`].
fn status_seen(place: &PressPlace) -> Seen {
    match RuntimeClient::connect(crate::lab_client_config(&place.state_root))
        .and_then(|client| client.status())
    {
        Ok(status) => Seen::of_status(&status, &place.instance),
        Err(error) => Seen::Unread(error.outcome()),
    }
}

/// The coordinator's rulings of 12-20 on S5, items 1, 2, 10 and 14: the answer of a press that
/// takes no look of its own (`key`, `do --capture`), `pressed` its own answer and `sent` whether
/// its input was or may have been sent, after the judgement its place and status read ask for
/// (`judging`, none where it made no read: a press refused before it, or a `do` that ended before
/// its press): [`judged_after`], then [`answer_after_press`] with the Runtime's looks.
pub(crate) fn answer_unlooked(
    pressed: CliOutcome<Value>,
    judging: Option<(PressPlace, Seen)>,
    sent: bool,
) -> CliOutcome<Value> {
    let Some((place, seen)) = judging else {
        return pressed;
    };
    let judged = judged_after(sent, &place, &seen);
    let look = PressLook {
        asked: None,
        pins: LookPins::default(),
    };
    answer_after_press(pressed, look, judged, &mut RuntimeLookPorts::new(&place))
}

/// A `RealtimeControl` the Runtime did not answer with its answer: the failure as one outcome,
/// whether it may have been sent with its effect unknown (`uncertain`: a receipt that did not come
/// in time, `runtime_receipt_timeout`), its text, and (a press's) whether one status read after a
/// refusal showed the takeover's hold gone. Since 0.12.195 also whether the Runtime may have done
/// some of it (`may_have_run`: [`may_have_been_sent`], a request it took and failed too, or
/// [`connection_ended`]), which a press in one action is read by.
#[derive(Debug)]
pub(crate) struct Unanswered {
    pub(crate) outcome: Outcome,
    pub(crate) uncertain: bool,
    pub(crate) text: String,
    pub(crate) hold_gone: bool,
    pub(crate) may_have_run: bool,
}

impl Unanswered {
    fn of(error: &RuntimeClientError) -> Self {
        Self {
            outcome: error.outcome(),
            uncertain: error.disposition() == RuntimeClientErrorClass::Uncertain,
            text: error.to_string(),
            hold_gone: false,
            may_have_run: may_have_been_sent(error) || connection_ended(error),
        }
    }

    /// An answer to a press in one action that does not say what became of its input, or completes
    /// though the input may have been sent, which no Runtime that takes the press gives: a result
    /// that does not fit the request, nothing known.
    fn without_its_press() -> Self {
        Self {
            outcome: Outcome::new(ClientCode::RuntimeResultUnexpected)
                .operation(ContractLocation::RealtimeControl.location()),
            uncertain: true,
            text: "the Runtime's answer does not say what became of the press".to_owned(),
            hold_gone: false,
            may_have_run: true,
        }
    }
}

/// What one `RealtimeControl` answered ([`ask`]).
#[derive(Debug)]
enum Asked {
    /// A completed receipt: the Runtime's answer.
    Answered(Box<RealtimeControlAnswer>),
    /// A failed receipt that carries the Runtime's answer (a judgement that fell short,
    /// `realtime_not_pressed`, `realtime_unconfirmed`): the answer and the receipt's outcome.
    FellShort(Box<RealtimeControlAnswer>, Outcome),
    /// No answer of the Runtime's.
    Unanswered(Box<Unanswered>),
}

/// What follows a plain press ([`judged_after`]).
#[derive(Debug)]
pub(crate) enum Judged {
    /// The press is answered as before (no takeover, a normal one, no judgement to ask); with
    /// this outcome as its warning when one is given (its status unread, its hold gone).
    AsBefore(Option<Outcome>),
    /// A realtime takeover's judgement: the Runtime's answer, and the outcome of its failed
    /// receipt when it fell short.
    Realtime {
        answer: Box<RealtimeControlAnswer>,
        fell_short: Option<Outcome>,
    },
    /// The judgement asked got no answer of the Runtime's.
    Unanswered(Box<Unanswered>),
}

/// What a plain press asked of its look: `--look`'s request when given (`tap`, `swipe` and
/// `long-tap`; `key` takes none), and the pins of the frames the press was sent on.
pub(crate) struct PressLook {
    pub(crate) asked: Option<LookRequest>,
    pub(crate) pins: LookPins,
}

/// Where the looks of a press or a realtime row come from: the look taken until still through the
/// Runtime's captures, the PNG of a frame a judgement read, and the look folder. The Runtime's
/// ([`RuntimeLookPorts`]), or a test's.
pub(crate) trait LookPorts {
    /// The look taken until still as `request` says, `pins` the pins of the call's frames so far
    /// (`look::settled_look`).
    fn settled(&mut self, request: &LookRequest, pins: LookPins) -> Value;
    /// The PNG of `frame`, read back from the Runtime's store and verified.
    fn frame_png(&mut self, frame: &ReadonlyObservation) -> CliOutcome<Vec<u8>>;
    /// The look folder (`look::look_directory`).
    fn directory(&self) -> CliOutcome<PathBuf>;
}

/// The Runtime's [`LookPorts`] for the application of a [`PressPlace`].
pub(crate) struct RuntimeLookPorts {
    endpoint: RuntimeCaptureEndpoint,
    state_root: PathBuf,
}

impl RuntimeLookPorts {
    pub(crate) fn new(place: &PressPlace) -> Self {
        Self {
            endpoint: RuntimeCaptureEndpoint::new(place.instance.clone(), place.state_root.clone()),
            state_root: place.state_root.clone(),
        }
    }
}

impl LookPorts for RuntimeLookPorts {
    fn settled(&mut self, request: &LookRequest, pins: LookPins) -> Value {
        look::look_on(&self.endpoint, request, pins)
    }

    fn frame_png(&mut self, frame: &ReadonlyObservation) -> CliOutcome<Vec<u8>> {
        read_projected_verified(&self.state_root, frame.artifact()).map_err(|error| {
            CliError::device(format!(
                "the frame the judgement read could not be read back: {error}"
            ))
        })
    }

    fn directory(&self) -> CliOutcome<PathBuf> {
        look::look_directory()
    }
}

/// The argument of the first of the four timings of a look taken until still that `flags` give
/// (a press's with `--look`); `None` when it gives none.
pub(crate) fn settle_timing(flags: &FlagArgs) -> Option<&'static str> {
    SETTLE_TIMINGS
        .iter()
        .find(|(flag, _)| flags.optional(flag).is_some())
        .map(|(_, argument)| *argument)
}

/// The coordinator's rulings of 12-20 on S5, item 4: a press that gives a timing of a look taken
/// until still (`given`, its argument) on an application its status read showed taken over
/// (`seen`) reads that application's realtime fact once (`host.realtime_holds`, on a connection of
/// its own, by prefix where the install root's manifest allows it) before anything is sent, and is
/// refused when the fact holds the takeover declared realtime: `validation_failed` with
/// `details{argument, reason: "conflicting"}`. Every other press reads nothing more. A read that
/// fails refuses the press with its failure, nothing sent: whether the takeover is realtime is not
/// known.
pub(crate) fn refuse_settle_timings(
    place: &PressPlace,
    seen: &Seen,
    given: Option<&'static str>,
) -> CliOutcome<()> {
    let (Some(argument), Seen::TakenOver(id)) = (given, seen) else {
        return Ok(());
    };
    let unread = |error: RuntimeClientError| {
        runtime_error(
            &error,
            "the application's realtime fact could not be read, so whether its takeover is \
             realtime (which takes no timing of a look taken until still) is not known; nothing \
             was sent",
        )
    };
    let client =
        RuntimeClient::connect(crate::lab_client_config(&place.state_root)).map_err(unread)?;
    let reading = runtime_facts::located_reading(crate::cli_module::place::program_root());
    let read = runtime_facts::read_as(
        &client,
        std::slice::from_ref(&REALTIME_HOLDS_FACT_KEY),
        &reading,
    )
    .map_err(unread)?;
    if !declared_realtime(&read.snapshot, &place.instance, id) {
        return Ok(());
    }
    Err(settle_timing_refused(argument))
}

/// The refusal of the timing `argument` of a look taken until still on a press of a realtime
/// takeover.
fn settle_timing_refused(argument: &str) -> CliError {
    CliError::usage(format!(
        "--{} is not given to a press under a realtime takeover: the Runtime pauses the battle \
         after the press and its screen is answered as the look, which is never taken until \
         still; nothing was sent",
        argument.replace('_', "-")
    ))
    .with_details(json!({"argument": argument, "reason": "conflicting"}))
}

/// Whether `snapshot` holds a row of `host.realtime_holds` declaring the application `instance`
/// realtime under the takeover `id` (its reason and its deadline both).
fn declared_realtime(snapshot: &RuntimeFactSnapshot, instance: &str, id: &TakeoverId) -> bool {
    snapshot
        .records
        .iter()
        .filter(|record| {
            record.key == REALTIME_HOLDS_FACT_KEY && record.scope == RuntimeFactScope::Runtime
        })
        .any(|record| match &record.value {
            FactValue::RecordList(rows) => rows.iter().any(|row| {
                row_text(row, ROW_ALIAS) == Some(instance)
                    && row_text(row, ROW_HOLD_REASON) == Some(id.hold_reason().as_str())
                    && matches!(
                        row.get(ROW_HOLD_DUE),
                        Some(FactScalar::TimestampMs(due)) if *due == id.deadline()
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

/// The coordinator's rulings of 12-20 on S5, items 2, 3, 9 and 14: what follows a plain press on
/// `place`, whose status read showed `seen`, `sent` whether its input was sent or may have been
/// (its answer a success, or a failure after its input went out or whose effect is not known:
/// [`may_have_been_sent`]). Nothing for a press whose input was surely not sent (refused before
/// it, no lease), for an application the read showed no takeover on, and for a press no status
/// read was made for. The outcome `lab_realtime_status_unread` (caused by the read's failure) when
/// the read failed. Under a takeover, one `RealtimeControl` asking what follows the press
/// (`after_press`) under its takeover id, on a connection of its own, its receipt waited for as
/// the contract's `realtime_control_receipt_wait` says ([`ask`]): a normal takeover is answered at
/// once and changes nothing; a realtime one is the judgement; a refusal after which one status
/// read shows the takeover's hold gone (it ended, was handed back or was displaced between the two
/// reads) is the press as before with the refusal as its outcome.
pub(crate) fn judged_after(sent: bool, place: &PressPlace, seen: &Seen) -> Judged {
    if !sent {
        return Judged::AsBefore(None);
    }
    let id = match seen {
        Seen::NotRead | Seen::NotServed | Seen::Free => return Judged::AsBefore(None),
        Seen::Unread(cause) => {
            return Judged::AsBefore(Some(
                Outcome::new(ActingctlCode::LabRealtimeStatusUnread)
                    .alias(place.instance.as_str())
                    .caused_by(cause.clone()),
            ));
        }
        Seen::TakenOver(id) => id,
    };
    let client = match RuntimeClient::connect(crate::lab_client_config(&place.state_root)) {
        Ok(client) => client,
        Err(error) => return Judged::Unanswered(Box::new(Unanswered::of(&error))),
    };
    match ask(
        &client,
        &place.instance,
        id,
        RealtimeAction::AfterPress,
        true,
    ) {
        Asked::Answered(answer) if answer.mode == RealtimeMode::Normal => Judged::AsBefore(None),
        Asked::Answered(answer) => Judged::Realtime {
            answer,
            fell_short: None,
        },
        Asked::FellShort(answer, outcome) => Judged::Realtime {
            answer,
            fell_short: Some(outcome),
        },
        Asked::Unanswered(unanswered) if unanswered.hold_gone => {
            Judged::AsBefore(Some(unanswered.outcome))
        }
        Asked::Unanswered(unanswered) => Judged::Unanswered(unanswered),
    }
}

/// The coordinator's rulings of 12-20 on S5, item 14: whether a request that failed with `error`
/// (a press's input) was, or may have been, performed. Not where the Runtime refused it (a denied
/// receipt) or the client never sent it (no receipt and nothing uncertain: refused before it, no
/// lease, a closed proxy); else it may have been (a receipt of a request it took, a receipt that
/// did not come, `runtime_receipt_timeout`).
pub(crate) fn may_have_been_sent(error: &RuntimeClientError) -> bool {
    match error.received_receipt() {
        Some(receipt) => receipt.state() != RuntimeReceiptState::Denied,
        None => error.disposition() == RuntimeClientErrorClass::Uncertain,
    }
}

/// Since 0.12.195 (the coordinator's ruling of 12-27 on the press in one action): whether a request
/// that failed with `error` lost its connection while it was written or before its receipt. The
/// client concludes that such a request was not performed when the same Runtime answers again
/// (`runtime_operation_unsupported`), or when its frame was not written whole; for a press neither is
/// proof enough to say it may be sent again, so what became of it counts as not known.
fn connection_ended(error: &RuntimeClientError) -> bool {
    error.received_receipt().is_none()
        && [
            ClientCode::RuntimeOperationUnsupported,
            ClientCode::RuntimeRequestWriteFailed,
        ]
        .into_iter()
        .any(|ended| error.code() == ended.code())
}

/// The coordinator's rulings of 12-20 on S5, item 14: whether a Lab operation (`do --capture`)
/// that failed with `error` may have pressed: as its answer's operation record says when the
/// Runtime answered (`effect` not `not_performed`), else as [`may_have_been_sent`] says.
pub(crate) fn lab_operation_may_have_run(error: &RuntimeClientError) -> bool {
    match error
        .lab_operation_answer()
        .and_then(|answer| answer.effect)
    {
        Some(effect) => effect != EffectDisposition::NotPerformed,
        None => may_have_been_sent(error),
    }
}

/// One `RealtimeControl` of `action` on the application `instance` under the takeover `id`, through
/// `client`, under a lease holder issued for it. A failed receipt is read as the takeover reads it
/// (`takeover::answered_on_failure`); with `check_hold`, a refusal (a denied receipt) is followed
/// by one status read on the same connection, which says whether the application still shows the
/// takeover's pause.
fn ask(
    client: &RuntimeClient,
    instance: &str,
    id: &TakeoverId,
    action: RealtimeAction,
    check_hold: bool,
) -> Asked {
    let holder = match takeover::issued_holder() {
        Ok(holder) => holder,
        Err(refusal) => {
            return Asked::Unanswered(Box::new(Unanswered {
                text: refusal.text.unwrap_or_default(),
                outcome: refusal.outcome,
                uncertain: false,
                hold_gone: false,
                may_have_run: false,
            }));
        }
    };
    match client.realtime_control(instance, holder, id.hold_reason().clone(), action) {
        Ok(answer) => Asked::Answered(Box::new(answer)),
        Err(error) => match takeover::answered_on_failure(&error, instance) {
            Some(answer) => Asked::FellShort(Box::new(answer.clone()), error.outcome()),
            None => {
                let denied = error
                    .received_receipt()
                    .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied);
                let hold_gone = check_hold && denied && hold_gone(client, instance, id);
                Asked::Unanswered(Box::new(Unanswered {
                    hold_gone,
                    ..Unanswered::of(&error)
                }))
            }
        },
    }
}

/// Whether one status read through `client` shows the application `instance` without the takeover
/// `id`'s pause; `false` when the read fails (the hold may stand).
fn hold_gone(client: &RuntimeClient, instance: &str, id: &TakeoverId) -> bool {
    match scheduling::instance_pause_shown(client, instance) {
        Ok(Some(pause)) => !id.holds(&pause),
        Ok(None) => true,
        Err(_) => false,
    }
}

/// The coordinator's rulings of 12-20 on S5, items 2, 3, 7 and 9: the answer of a plain press
/// `pressed`, `look` what it asked of its look, after `judged` ([`judged_after`]).
/// - **As before**: the press's answer, and with `--look` the look taken until still
///   (`look::after_press`), byte for byte as without a takeover; a warning given is the answer's
///   `warnings`, after its members.
/// - **Realtime**: the answer gains `realtime` (the judgement, as `takeover` answers it) and `look`:
///   made from the judgement's last frame where it found or made the battle paused, taken until
///   still from there on where it found no battle ([`realtime_look`]). A judgement that fell short
///   fails the row with the receipt's outcome, `details{press, press_sent, realtime, look,
///   outcome}`.
/// - **Unanswered**: the row fails with that outcome, `details{press, press_sent, outcome}` and
///   `result_unknown` true where the judgement may have been sent; the press is never sent again.
///
/// A press that failed is its failure ([`failed_after_press`]).
pub(crate) fn answer_after_press(
    pressed: CliOutcome<Value>,
    look: PressLook,
    judged: Judged,
    ports: &mut impl LookPorts,
) -> CliOutcome<Value> {
    let PressLook { asked, pins } = look;
    let press = match pressed {
        Ok(press) => press,
        Err(error) => return failed_after_press(error, asked, pins, judged, ports),
    };
    match judged {
        Judged::AsBefore(warning) => as_before(Ok(press), asked, pins, ports)
            .map(|answer| warned(answer, warning.map(|outcome| cli_line::warning(&outcome)))),
        Judged::Realtime { answer, fell_short } => {
            let realtime = takeover::realtime_view(&answer);
            let look = realtime_look(&answer, asked.as_ref(), pins, ports);
            match fell_short {
                None => Ok(with_realtime(press, realtime, look)),
                Some(outcome) => {
                    let mut details = Map::new();
                    details.insert(PRESS.to_owned(), press);
                    details.insert(PRESS_SENT.to_owned(), Value::Bool(true));
                    let details = with_realtime(Value::Object(details), realtime, look);
                    Err(fell_short_error(
                        &outcome,
                        details,
                        "the press was sent (never send it again) and the realtime takeover's \
                         judgement after it fell short: the game may still run; look at the \
                         answer's image, then pause it with realtime pause or press again as the \
                         screen asks",
                    ))
                }
            }
        }
        Judged::Unanswered(unanswered) => {
            let mut details = Map::new();
            details.insert(PRESS.to_owned(), press);
            details.insert(PRESS_SENT.to_owned(), Value::Bool(true));
            if unanswered.uncertain {
                details.insert(RESULT_UNKNOWN.to_owned(), Value::Bool(true));
            }
            if !pins.is_empty() {
                details.insert(LOOK.to_owned(), pins.alone());
            }
            let message = if unanswered.uncertain {
                format!(
                    "the press was sent (never send it again); the judgement after it was sent \
                     too and its result is not known ({}): the game may be paused or running; \
                     look at the screen first",
                    unanswered.text
                )
            } else {
                format!(
                    "the press was sent (never send it again); the judgement after it failed \
                     ({}): the game may still run; look at the screen, then pause it with \
                     realtime pause",
                    unanswered.text
                )
            };
            Err(unanswered_error(&unanswered.outcome, details, &message))
        }
    }
}

/// The coordinator's rulings of 12-20 on S5, item 14: the answer of a press that failed, `error`
/// its failure, after `judged`. A press whose input was surely not sent asks no judgement
/// ([`judged_after`]), and nor does one under no takeover: its failure as before, with `--look`
/// the pins of its frames as `details.look`. One whose input went out, or may have, and that was
/// judged keeps its failure, its code, its class and every member of its details as they were
/// (details that are no object move to `details.details`), its details gaining after them
/// `realtime` (the judgement, as `takeover` answers it) and `look` (made as after a press that
/// answered, [`realtime_look`]) where the Runtime judged, and `realtime_outcome` (the outcome in
/// full) where the judgement fell short (its receipt's), got no answer (its failure), could not be
/// asked under the hold any more (the refusal), or the status was not read
/// (`lab_realtime_status_unread`): a member of its own, beside `realtime`, so that the failure's
/// own `details.outcome`, which its line's values come from, stays the press's. Its message says
/// where the judgement is.
fn failed_after_press(
    mut error: CliError,
    asked: Option<LookRequest>,
    pins: LookPins,
    judged: Judged,
    ports: &mut impl LookPorts,
) -> CliOutcome<Value> {
    let (realtime, look, outcome) = match judged {
        Judged::AsBefore(None) => return as_before(Err(error), asked, pins, ports),
        Judged::Realtime { answer, fell_short } => (
            takeover::realtime_view(&answer),
            realtime_look(&answer, asked.as_ref(), pins, ports),
            fell_short,
        ),
        Judged::AsBefore(Some(outcome)) => (
            None,
            (!pins.is_empty()).then(|| pins.alone()),
            Some(outcome),
        ),
        Judged::Unanswered(unanswered) => (
            None,
            (!pins.is_empty()).then(|| pins.alone()),
            Some(unanswered.outcome),
        ),
    };
    let mut details = match error.details.take() {
        Some(Value::Object(details)) => details,
        Some(other) => Map::from_iter([(DETAILS.to_owned(), other)]),
        None => Map::new(),
    };
    let judged_now = realtime.is_some();
    let fell_short = judged_now && outcome.is_some();
    if let Some(realtime) = realtime {
        details.insert(REALTIME.to_owned(), realtime);
    }
    if let Some(look) = look {
        details.insert(LOOK.to_owned(), look);
    }
    if let Some(outcome) = &outcome {
        details.insert(
            REALTIME_OUTCOME.to_owned(),
            cli_line::outcome_value(outcome, Detail::Full),
        );
    }
    error.message = if fell_short {
        format!(
            "{}; the press may have been sent (never send it again) and the realtime takeover's \
             judgement after it fell short (details.realtime, details.realtime_outcome): the \
             game may still run; look at details.look, then pause it with realtime pause",
            error.message
        )
    } else if judged_now {
        format!(
            "{}; the press may have been sent (never send it again): the realtime takeover's \
             judgement after it is details.realtime, the screen details.look",
            error.message
        )
    } else {
        format!(
            "{}; the press may have been sent (never send it again) and no realtime judgement \
             after it was made (details.realtime_outcome): the game may still run; look at the \
             screen, then pause it with realtime pause",
            error.message
        )
    };
    Err(error.with_details(Value::Object(details)))
}

/// The press's answer as before: as it is, or with `--look` (`asked`) the look taken until still
/// after it (`look::after_press`, `pins` the pins of the frames it was sent on).
fn as_before(
    pressed: CliOutcome<Value>,
    asked: Option<LookRequest>,
    pins: LookPins,
    ports: &mut impl LookPorts,
) -> CliOutcome<Value> {
    match asked {
        None => pressed,
        Some(request) => look::after_press(pressed, pins, |pins| ports.settled(&request, pins)),
    }
}

/// `answer` with `warning`, when one is given, as its member `warnings` after its own.
fn warned(mut answer: Value, warning: Option<Value>) -> Value {
    if let (Some(warning), Value::Object(members)) = (warning, &mut answer) {
        members.insert(WARNINGS.to_owned(), Value::Array(vec![warning]));
    }
    answer
}

/// `holder` (an answer or a failure's details) with `realtime` and `look` after its members, each
/// when there is one.
fn with_realtime(mut holder: Value, realtime: Option<Value>, look: Option<Value>) -> Value {
    if let Value::Object(members) = &mut holder {
        if let Some(realtime) = realtime {
            members.insert(REALTIME.to_owned(), realtime);
        }
        if let Some(look) = look {
            members.insert(LOOK.to_owned(), look);
        }
    }
    holder
}

/// The look of a realtime judgement (`answer`'s judgement, or a step's resume where it has none):
/// where it found no battle (`not_in_battle`), the look taken until still from there on, with no
/// wait before its first capture (`LookRequest::after_judgement`); else made from the last frame it
/// read (`look::frame_look`), its image's edge and bound `asked`'s (a press's `--look`) or the
/// defaults. `pins` are the pins of the press's own frames. A look that could not be made is its
/// failure (`look::failure`); `None` for an answer without a judgement.
fn realtime_look(
    answer: &RealtimeControlAnswer,
    asked: Option<&LookRequest>,
    pins: LookPins,
    ports: &mut impl LookPorts,
) -> Option<Value> {
    let judgement = answer.judgement.as_deref().or(answer.resumed.as_deref())?;
    if judgement.verdict == Some(RealtimeVerdict::NotInBattle) {
        return Some(match LookRequest::after_judgement(asked) {
            Ok(request) => ports.settled(&request, pins),
            Err(error) => look::failure(&error, &pins),
        });
    }
    let request = match asked {
        Some(asked) => Ok(*asked),
        None => LookRequest::after_judgement(None),
    };
    let made = match (request, judgement.frames.last()) {
        (Err(error), _) => Err(error),
        (Ok(_), None) => Err(CliError::device(
            "the judgement listed no frame to make the look from",
        )),
        (Ok(request), Some(last)) => match ports.frame_png(&last.frame.observation) {
            Err(error) => Err(error),
            Ok(png) => look::frame_look(
                &png,
                &request,
                (judgement.waited_ms, judgement.captures),
                &pins,
                || ports.directory(),
            ),
        },
    };
    Some(made.unwrap_or_else(|error| look::failure(&error, &pins)))
}

/// The failure of a row whose realtime judgement fell short: the receipt's outcome (its code the
/// line's, its values in `details.outcome`), `details` beside it.
fn fell_short_error(outcome: &Outcome, details: Value, message: &str) -> CliError {
    let mut details = details;
    if let Value::Object(members) = &mut details {
        members.insert(
            OUTCOME.to_owned(),
            cli_line::outcome_value(outcome, Detail::Full),
        );
    }
    CliError::new(
        ErrorKind::DeviceInstance,
        outcome.code().as_str(),
        message,
        &[],
    )
    .with_details(details)
}

/// The failure of a row whose `RealtimeControl` got no answer of the Runtime's: its outcome (its
/// code the line's, its values in `details.outcome`), `details` beside it.
fn unanswered_error(outcome: &Outcome, mut details: Map<String, Value>, message: &str) -> CliError {
    details.insert(
        OUTCOME.to_owned(),
        cli_line::outcome_value(outcome, Detail::Full),
    );
    CliError::new(
        ErrorKind::RuntimeUnavailable,
        outcome.code().as_str(),
        message,
        &[],
    )
    .with_details(Value::Object(details))
}

/// A Runtime failure that sent or changed nothing of a row: its outcome (its code the line's, its
/// values in `details.outcome`), `text` and the failure as its message.
fn runtime_error(error: &RuntimeClientError, text: &str) -> CliError {
    outcome_error(
        &error.outcome(),
        ErrorKind::RuntimeUnavailable,
        &format!("{text}: {error}"),
    )
}

/// A refusal of the takeover module's (a Runtime too old, a holder not issued), as a row's failure.
fn refusal_error(refusal: &Refusal) -> CliError {
    outcome_error(
        &refusal.outcome,
        ErrorKind::SafetyBlocked,
        refusal
            .text
            .as_deref()
            .unwrap_or("refused before anything was sent"),
    )
}

/// `outcome` as a row's failure of `class`: its code the line's, its values in `details.outcome`.
fn outcome_error(outcome: &Outcome, class: ErrorKind, message: &str) -> CliError {
    let mut details = Map::new();
    details.insert(
        OUTCOME.to_owned(),
        cli_line::outcome_value(outcome, Detail::Full),
    );
    CliError::new(class, outcome.code().as_str(), message, &[]).with_details(Value::Object(details))
}

/// `realtime pause|resume|step` (the coordinator's rulings of 12-20 on S5, item 6; actinglab's own
/// commands of the rows of those words, the debugging module's, entry `lab` only). Each parses its
/// command line by its read list first, then refuses a dry run (`dry_run_unsupported`: it presses)
/// and a Runtime too old (`takeover::realtime_served`, the install root's manifest declaring
/// `runtime-client` 35 or later), before anything is read or sent; then [`row_answer`].
pub(crate) fn run_realtime(
    subcommand: &str,
    global: &GlobalOptions,
    args: &[String],
) -> CliOutcome<Value> {
    match subcommand {
        "pause" => run_row(global, args, &REALTIME_PAUSE_READS, |_| {
            Ok(RealtimeAction::AfterPress)
        }),
        "resume" => run_row(global, args, &REALTIME_RESUME_READS, |_| {
            Ok(RealtimeAction::Resume)
        }),
        "step" => run_row(global, args, &REALTIME_STEP_READS, step_action),
        other => Err(CliError::usage(format!(
            "unknown actinglab command: realtime {other}"
        ))),
    }
}

/// One realtime row: its command line parsed by `reads`, its action from it (`action`), then the
/// refusals before anything is read or sent, then [`row_answer`] through the Runtime's looks.
fn run_row(
    global: &GlobalOptions,
    args: &[String],
    reads: &'static FlagReads,
    action: impl FnOnce(&FlagArgs) -> CliOutcome<RealtimeAction>,
) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_reading(args, reads)?;
    let action = action(&flags)?;
    crate::dry_run_gate::refuse(global, reads.row, None, Value::Null)?;
    let root = crate::cli_module::place::program_root().ok();
    takeover::realtime_served(root.as_deref()).map_err(|refusal| refusal_error(&refusal))?;
    let config = read_user_config()?;
    let place = PressPlace {
        instance: resolve_instance_id(global, &config)?,
        state_root: runtime_state_root()?,
    };
    let mut ports = RuntimeLookPorts::new(&place);
    row_answer(&place, action, &mut ports)
}

/// `realtime step`'s action: `--ms`, a whole number of milliseconds from 1 to
/// `MAX_REALTIME_STEP_MS` (10000, the contract's constant), else `validation_failed` with
/// `details{argument: "ms", reason}`: `required`, `wrong_type` or `range` (with `value`, `min`,
/// `max`).
fn step_action(flags: &FlagArgs) -> CliOutcome<RealtimeAction> {
    let Some(value) = flags.optional(MS) else {
        return Err(CliError::usage(format!(
            "{STEP_ROW} takes {MS} <milliseconds>, 1 to {MAX_REALTIME_STEP_MS}"
        ))
        .with_details(json!({"argument": MS_ARGUMENT, "reason": "required"})));
    };
    running_ms(MS, MS_ARGUMENT, &value, 1).map(|run_ms| RealtimeAction::Step { run_ms })
}

/// How long a battle runs, `value` of the flag `flag` (`argument` its name through MCP): a whole
/// number of milliseconds from `least` to `MAX_REALTIME_STEP_MS`, else `validation_failed` with
/// `details{argument, reason}`: `wrong_type` (with `value`) or `range` (with `value`, `min`, `max`).
fn running_ms(flag: &str, argument: &str, value: &str, least: u64) -> CliOutcome<u64> {
    let run_ms = value.parse::<u64>().map_err(|_| {
        CliError::usage(format!(
            "{flag} takes a whole number of milliseconds, got {value}"
        ))
        .with_details(json!({
            "argument": argument,
            "reason": crate::commands::device_commands::NOT_A_WHOLE_NUMBER,
            "value": value
        }))
    })?;
    if !(least..=MAX_REALTIME_STEP_MS).contains(&run_ms) {
        return Err(CliError::usage(format!(
            "{flag} (MCP {argument}) must be in {least}..={MAX_REALTIME_STEP_MS}, got {run_ms}"
        ))
        .with_details(json!({
            "argument": argument,
            "reason": "range",
            "value": run_ms,
            "min": least,
            "max": MAX_REALTIME_STEP_MS
        })));
    }
    Ok(run_ms)
}

/// A realtime row on `place` (the coordinator's rulings of 12-20 on S5, items 2, 6, 7 and 9): one
/// status read on one connection, whose application's pause gives the takeover id (none:
/// `lab_realtime_takeover_missing`, nothing sent), then on the same connection one `RealtimeControl`
/// of `action` under it ([`ask`]). Its answer: `{instance, realtime, look}` (the look as a press's,
/// [`realtime_look`]). Fix round (item 11): `realtime pause` under a normal takeover, which the
/// Runtime answers with its mode without judging, fails (exit 1) with the code the Runtime fails a
/// `resume` or a `step` with there (`SharedCode::RealtimeNotDeclared`: `alias`, `hold_reason`),
/// `details{instance, outcome}`, as that refusal does. A judgement that fell short fails
/// the row with the receipt's outcome, `details{instance, realtime, look, outcome}`; any other
/// failure of the request fails it with its outcome as it is (the Runtime's refusal, such as
/// `realtime_hold_missing` or `realtime_not_declared`, untouched), `details{instance, outcome}`, and
/// `request_sent` and `result_unknown` true where it may have been sent with its effect unknown:
/// never send it again before looking.
pub(crate) fn row_answer(
    place: &PressPlace,
    action: RealtimeAction,
    ports: &mut impl LookPorts,
) -> CliOutcome<Value> {
    let (client, id) = shown_takeover(place)?;
    let mut details = Map::new();
    details.insert(INSTANCE.to_owned(), json!(place.instance));
    match ask(&client, &place.instance, &id, action, false) {
        // The coordinator's rulings of 12-20 on S5, item 11: `realtime pause` under a normal
        // takeover (the Runtime answers its mode at once, judging nothing) fails as the Runtime
        // fails a `resume` or a `step` there, with the contract's code and its values.
        Asked::Answered(answer) if answer.mode == RealtimeMode::Normal => Err(unanswered_error(
            &not_declared(place, &id),
            details,
            "the application's takeover is normal, not realtime: nothing was judged or pressed; a \
             normal takeover has nothing to pause",
        )),
        Asked::Answered(answer) => {
            let realtime = takeover::realtime_view(&answer);
            let look = realtime_look(&answer, None, LookPins::default(), ports);
            Ok(with_realtime(Value::Object(details), realtime, look))
        }
        Asked::FellShort(answer, outcome) => {
            let realtime = takeover::realtime_view(&answer);
            let look = realtime_look(&answer, None, LookPins::default(), ports);
            Err(fell_short_error(
                &outcome,
                with_realtime(Value::Object(details), realtime, look),
                "the realtime takeover's judgement fell short: the game's state is as the \
                 answer's image shows, not as asked; never send the row again before looking",
            ))
        }
        Asked::Unanswered(unanswered) => Err(row_unanswered(&place.instance, &unanswered)),
    }
}

/// The outcome of a request that needs a realtime takeover on the application of `place`, whose
/// takeover `id` is normal: the contract's `realtime_not_declared` with its values, as the Runtime
/// fails one there.
fn not_declared(place: &PressPlace, id: &TakeoverId) -> Outcome {
    Outcome::new(SharedCode::RealtimeNotDeclared)
        .alias(place.instance.as_str())
        .hold_reason(id.hold_reason().as_str())
}

/// One status read of the Runtime of `place` on a connection it hands on, whose application's pause
/// gives the takeover id a realtime request is sent under; none is `lab_realtime_takeover_missing`,
/// nothing sent.
fn shown_takeover(place: &PressPlace) -> CliOutcome<(RuntimeClient, TakeoverId)> {
    let unreached = |error: RuntimeClientError| {
        runtime_error(
            &error,
            "the application's status could not be read; nothing was sent",
        )
    };
    let client =
        RuntimeClient::connect(crate::lab_client_config(&place.state_root)).map_err(unreached)?;
    let status = client.status().map_err(unreached)?;
    let Some(row) = status
        .instances()
        .iter()
        .find(|row| row.instance_alias() == place.instance)
    else {
        return Err(CliError::instance(format!(
            "the runtime status lists no instance {}; nothing was sent",
            place.instance
        )));
    };
    let Some(id) = row.pause().and_then(TakeoverId::of_pause) else {
        let mut missing =
            Outcome::new(ActingctlCode::LabRealtimeTakeoverMissing).alias(place.instance.as_str());
        if let Some(pause) = row.pause() {
            missing = missing.pause_reason(pause.pause_reason.as_str());
        }
        return Err(outcome_error(
            &missing,
            ErrorKind::SafetyBlocked,
            "the application's status shows no takeover's hold, whose takeover id the row sends \
             under; take it over in realtime mode first; nothing was sent",
        ));
    };
    Ok((client, id))
}

/// The failure of a realtime row whose `RealtimeControl` got no answer of the Runtime's
/// (`unanswered`): its outcome as it is (the Runtime's refusal untouched), `details{instance,
/// outcome}`, and `request_sent` and `result_unknown` true where it may have been sent with its
/// effect unknown (`runtime_receipt_timeout`): never send it again before looking.
pub(crate) fn row_unanswered(instance: &str, unanswered: &Unanswered) -> CliError {
    let mut details = Map::new();
    details.insert(INSTANCE.to_owned(), json!(instance));
    if unanswered.uncertain {
        details.insert(REQUEST_SENT.to_owned(), Value::Bool(true));
        details.insert(RESULT_UNKNOWN.to_owned(), Value::Bool(true));
    }
    let message = if unanswered.uncertain {
        format!(
            "the request was sent and its result is not known ({}): the game may be paused or \
             running; look at the screen before sending it again",
            unanswered.text
        )
    } else {
        format!("the Runtime did not judge it: {}", unanswered.text)
    };
    unanswered_error(&unanswered.outcome, details, &message)
}

/// Since 0.12.195: what `--resume-first` asks of a press: how long the battle runs on after it
/// before it is paused again (`--run-ms`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResumeFirst {
    run_ms: u64,
}

impl ResumeFirst {
    /// What the flags of `tap`, `swipe`, `long-tap` or `key` ask, checked before anything is read or
    /// sent: `None` without `--resume-first`, when `--run-ms` is refused (`resume_first_only`). Each
    /// refusal is `validation_failed` with `details{argument, reason}`: `--run-ms` no whole number
    /// (`wrong_type`) or out of 0 to `MAX_REALTIME_STEP_MS` (`range`); `conflicting` for a dry run,
    /// which sends no press, for `--record`, whose press is the recording's, and for a timing of a
    /// look taken until still, which no press of a realtime takeover takes.
    pub(crate) fn of_press(flags: &FlagArgs, dry_run: bool) -> CliOutcome<Option<Self>> {
        let given = flags.optional(RUN_MS);
        if !flags.bool(RESUME_FIRST) {
            return match given {
                None => Ok(None),
                Some(_) => Err(CliError::usage(format!(
                    "{RUN_MS} is accepted only with {RESUME_FIRST}"
                ))
                .with_details(json!({
                    "argument": RUN_MS_ARGUMENT,
                    "reason": RESUME_FIRST_ONLY
                }))),
            };
        }
        let run_ms = given
            .map(|value| running_ms(RUN_MS, RUN_MS_ARGUMENT, &value, 0))
            .transpose()?
            .unwrap_or(0);
        if dry_run || flags.bool("--record") {
            return Err(CliError::usage(format!(
                "{RESUME_FIRST} is given neither with --record, whose press is a step of the \
                 recording, nor with a dry run, which sends no press"
            ))
            .with_details(json!({"argument": RESUME_FIRST_ARGUMENT, "reason": "conflicting"})));
        }
        match settle_timing(flags) {
            Some(argument) => Err(settle_timing_refused(argument)),
            None => Ok(Some(Self { run_ms })),
        }
    }
}

/// Since 0.12.195: a press sent with `--resume-first`: its input, its words as the command's answer
/// gives them (`action`), and what the switch asks.
#[derive(Debug, Clone)]
pub(crate) struct ResumedPress {
    pub(crate) input: InputAction,
    pub(crate) action: Value,
    pub(crate) resume_first: ResumeFirst,
}

/// Since 0.12.195 (the coordinator's rulings of 12-27 on the press in one action): `press` on
/// `place`, sent once as the Runtime's `RealtimeControl` `press`: the battle resumed and seen running,
/// the input sent, the battle paused again, under one lease of the Runtime's. Refused before it, with
/// nothing sent and the refusal of any press not submitted ([`realtime_takeover`]): a Runtime that
/// does not take it, an application under no takeover or a normal one. `root` is the install root,
/// `asked` the press's `--look`, whose edge the look takes.
/// - **Sent**: `{status, instance, action, run_ms, agent_press, resend, realtime, look}`, `status` and
///   `agent_press` `sent`.
/// - **Not sent**, the Runtime having completed the request: the screen was no running battle when
///   the press's turn came; the row fails with `lab_realtime_press_not_sent`, the same details as one
///   that fell short ([`press_not_sent`]).
/// - **Fell short**: the row fails with the receipt's outcome, `details{instance, action, run_ms,
///   agent_press, resend, realtime, look, outcome}`. Where the battle may run on with no pause judged
///   ([`may_run_unpaused`]) one after-press follows ([`paused_after`]): its judgement is
///   `realtime.judgement` and its last frame the look, and where it fell short or got no answer its
///   outcome is `realtime_outcome`.
/// - **No answer**: [`press_unanswered`].
pub(crate) fn press_resumed(
    place: &PressPlace,
    root: Option<&Path>,
    press: &ResumedPress,
    asked: Option<LookRequest>,
    ports: &mut impl LookPorts,
) -> CliOutcome<Value> {
    let (client, id) = realtime_takeover(place, root).map_err(input_not_submitted)?;
    let action = RealtimeAction::Press {
        input: press.input.clone(),
        run_ms: press.resume_first.run_ms,
    };
    let answered = ask(&client, &place.instance, &id, action, false);
    drop(client);
    let seen = Seen::TakenOver(id);
    let (answer, fell_short) = match answered {
        Asked::Answered(answer) => (answer, None),
        Asked::FellShort(answer, outcome) => (answer, Some(outcome)),
        Asked::Unanswered(unanswered) => {
            return Err(press_unanswered(
                place,
                press,
                &seen,
                &unanswered,
                asked,
                ports,
            ));
        }
    };
    // An input that may have been sent never completes its request (`RealtimeControlAnswer`).
    let told = answer
        .agent_press
        .filter(|told| fell_short.is_some() || *told != RealtimeAgentPress::Uncertain);
    let Some(agent_press) = told else {
        let unanswered = Unanswered::without_its_press();
        return Err(press_unanswered(
            place,
            press,
            &seen,
            &unanswered,
            asked,
            ports,
        ));
    };
    let members = press_members(place, press, Some(agent_press), resend(agent_press));
    let Some(outcome) = fell_short else {
        let realtime = takeover::realtime_view(&answer);
        let look = realtime_look(&answer, asked.as_ref(), LookPins::default(), ports);
        if agent_press != RealtimeAgentPress::Sent {
            let details = with_battle(members, realtime, look, None);
            return Err(press_not_sent(place, &answer, details));
        }
        let mut line = Map::new();
        line.insert(STATUS.to_owned(), json!(agent_press));
        line.extend(members);
        return Ok(with_realtime(Value::Object(line), realtime, look));
    };
    let mut answer = *answer;
    let (look, after) = if may_run_unpaused(&answer) {
        let after = paused_after(place, &seen, asked, ports);
        answer.judgement = after.answer.and_then(|after| after.judgement);
        (after.look, after.outcome)
    } else {
        let look = realtime_look(&answer, asked.as_ref(), LookPins::default(), ports);
        (look, None)
    };
    let message = fell_short_text(agent_press, &answer);
    let realtime = takeover::realtime_view(&answer);
    let details = with_battle(members, realtime, look, after.as_ref());
    Err(fell_short_error(&outcome, Value::Object(details), &message))
}

/// The failure of a press with `--resume-first` whose request the Runtime completed without sending
/// it (`answer`): the screen was no running battle when its turn came, which `realtime_screen` of
/// `lab_realtime_press_not_sent` tells in two (the coordinator's rulings of 12-27 on it), its message
/// how to send the press in each. The battle paused again after the resume led to another page is
/// `paused_again`; every other such answer judged a page of the package that is no battle's, from the
/// start or after the resume and to the end, `out_of_battle`. A resume that was not pressed or not
/// confirmed, and a press that was refused, are the Runtime's own shortfalls and never come here.
/// `details` are the members of a press that fell short.
fn press_not_sent(
    place: &PressPlace,
    answer: &RealtimeControlAnswer,
    details: Map<String, Value>,
) -> CliError {
    let paused = answer.judgement.as_deref().is_some_and(|judgement| {
        matches!(
            judgement.verdict,
            Some(RealtimeVerdict::Paused | RealtimeVerdict::AlreadyPaused)
        )
    });
    let (screen, message) = if paused {
        (
            RealtimeScreen::PausedAgain,
            "the press was not sent: another page came after the resume, and the battle is paused \
             again; to press it, send it again with resume_first",
        )
    } else {
        (
            RealtimeScreen::OutOfBattle,
            "the press was not sent: the screen is not in a battle; to press it, send it again \
             without resume_first",
        )
    };
    let outcome = Outcome::new(ActingctlCode::LabRealtimePressNotSent)
        .alias(place.instance.as_str())
        .realtime_screen(screen);
    fell_short_error(&outcome, Value::Object(details), message)
}

/// The takeover a press with `--resume-first` on `place` is sent under, with the connection that
/// read it: the Runtime of the install root `root` takes the press
/// (`takeover::realtime_press_served`), the application's status shows a takeover's hold
/// ([`shown_takeover`]) and its realtime fact, read on the same connection, holds that takeover
/// declared realtime; a normal one is `realtime_not_declared`, as the Runtime refuses it. Each
/// refusal comes before the press is sent.
fn realtime_takeover(
    place: &PressPlace,
    root: Option<&Path>,
) -> CliOutcome<(RuntimeClient, TakeoverId)> {
    takeover::realtime_press_served(root).map_err(|refusal| refusal_error(&refusal))?;
    let (client, id) = shown_takeover(place)?;
    let read = runtime_facts::read(
        &client,
        std::slice::from_ref(&REALTIME_HOLDS_FACT_KEY),
        root,
    )
    .map_err(|error| {
        runtime_error(
            &error,
            "the application's realtime fact could not be read, so whether its takeover is \
             realtime (which resume_first needs) is not known; nothing was sent",
        )
    })?;
    if declared_realtime(&read.snapshot, &place.instance, &id) {
        return Ok((client, id));
    }
    Err(outcome_error(
        &not_declared(place, &id),
        ErrorKind::SafetyBlocked,
        "the application's takeover is normal, not realtime, and only a realtime one resumes its \
         battle and pauses it again: switch it with takeover mode, or press without resume_first; \
         nothing was sent",
    ))
}

/// The members of the answer, or of a failure's details, that say which press with `--resume-first`
/// it is of: `{instance, action, run_ms, agent_press?, resend}`, `agent_press` as the Runtime said it
/// (absent where it said nothing).
fn press_members(
    place: &PressPlace,
    press: &ResumedPress,
    agent_press: Option<RealtimeAgentPress>,
    resend: &str,
) -> Map<String, Value> {
    let mut members = Map::new();
    members.insert(INSTANCE.to_owned(), json!(place.instance));
    members.insert(ACTION.to_owned(), press.action.clone());
    members.insert(RUN_MS_ARGUMENT.to_owned(), json!(press.resume_first.run_ms));
    if let Some(agent_press) = agent_press {
        members.insert(AGENT_PRESS.to_owned(), json!(agent_press));
    }
    members.insert(RESEND.to_owned(), json!(resend));
    members
}

/// Whether a press the Runtime answered with `agent_press` may be sent again.
const fn resend(agent_press: RealtimeAgentPress) -> &'static str {
    match agent_press {
        RealtimeAgentPress::Sent => RESEND_NEVER,
        RealtimeAgentPress::NotSent => RESEND_ALLOWED,
        RealtimeAgentPress::Uncertain => RESEND_LOOK_FIRST,
    }
}

/// Whether the battle of a press that fell short may run on with nobody having judged its pause: it
/// was seen running, or its resume was pressed, and the Runtime judged no pause after it. So it is
/// after a press that failed at its device, which ends the request's lease, and after any other
/// press, sent or refused, or a resume not confirmed, where the lease, the hold or a capture was
/// lost before the pause could be judged. A pause the Runtime judged is not asked again, though it
/// fell short, and nothing is asked where nothing was pressed.
fn may_run_unpaused(answer: &RealtimeControlAnswer) -> bool {
    answer.judgement.is_none()
        && answer
            .resumed
            .as_deref()
            .is_some_and(|resumed| resumed.saw_battle_run() || resumed.presses > 0)
}

/// What the one after-press that follows such a press gave ([`paused_after`]): the Runtime's answer
/// and the look made from it where it judged, and the outcome of a judgement that fell short, was
/// refused or got no answer.
struct PausedAfter {
    answer: Option<Box<RealtimeControlAnswer>>,
    look: Option<Value>,
    outcome: Option<Outcome>,
}

/// The one judgement of the pause asked after a press that may have left its battle running, as after
/// any press that was or may have been sent ([`judged_after`]).
fn paused_after(
    place: &PressPlace,
    seen: &Seen,
    asked: Option<LookRequest>,
    ports: &mut impl LookPorts,
) -> PausedAfter {
    match judged_after(true, place, seen) {
        Judged::Realtime { answer, fell_short } => PausedAfter {
            look: realtime_look(&answer, asked.as_ref(), LookPins::default(), ports),
            answer: Some(answer),
            outcome: fell_short,
        },
        Judged::AsBefore(outcome) => PausedAfter {
            answer: None,
            look: None,
            outcome,
        },
        Judged::Unanswered(unanswered) => PausedAfter {
            answer: None,
            look: None,
            outcome: Some(unanswered.outcome),
        },
    }
}

/// `details` with what is known of the battle after the press: `realtime`, `look` and, of an
/// after-press that did not see it paused, `realtime_outcome` (in full), each when there is one.
fn with_battle(
    mut details: Map<String, Value>,
    realtime: Option<Value>,
    look: Option<Value>,
    after: Option<&Outcome>,
) -> Map<String, Value> {
    if let Some(realtime) = realtime {
        details.insert(REALTIME.to_owned(), realtime);
    }
    if let Some(look) = look {
        details.insert(LOOK.to_owned(), look);
    }
    if let Some(after) = after {
        details.insert(
            REALTIME_OUTCOME.to_owned(),
            cli_line::outcome_value(after, Detail::Full),
        );
    }
    details
}

/// The failure of a press with `--resume-first` whose request got no answer of the Runtime's
/// (`unanswered`), its outcome as it is. One surely not taken (a refusal, no request sent) sent
/// nothing: `details{instance, action, run_ms, resend: allowed, outcome}`. One the Runtime may have
/// done some of (it failed it without an answer, its receipt did not come, or the connection ended,
/// the same Runtime answering again or not) may have pressed:
/// `resend` `look_first`, `request_sent` and `result_unknown` true, and one after-press follows
/// ([`paused_after`]), its `realtime`, `look` and `realtime_outcome` as after a press that fell short.
fn press_unanswered(
    place: &PressPlace,
    press: &ResumedPress,
    seen: &Seen,
    unanswered: &Unanswered,
    asked: Option<LookRequest>,
    ports: &mut impl LookPorts,
) -> CliError {
    if !unanswered.may_have_run {
        return unanswered_error(
            &unanswered.outcome,
            press_members(place, press, None, RESEND_ALLOWED),
            &format!(
                "the Runtime did not take the press: nothing of it was sent ({})",
                unanswered.text
            ),
        );
    }
    let mut members = press_members(place, press, None, RESEND_LOOK_FIRST);
    members.insert(REQUEST_SENT.to_owned(), Value::Bool(true));
    members.insert(RESULT_UNKNOWN.to_owned(), Value::Bool(true));
    let after = paused_after(place, seen, asked, ports);
    let judged = after.answer.as_deref();
    let message = format!(
        "what became of the press is not known ({}): it may have been sent; look at the screen \
         before sending it again; {}",
        unanswered.text,
        battle_text(judged.and_then(|answer| answer.judgement.as_deref()))
    );
    let realtime = judged.and_then(takeover::realtime_view);
    let details = with_battle(members, realtime, after.look, after.outcome.as_ref());
    unanswered_error(&unanswered.outcome, details, &message)
}

/// The message of a press with `--resume-first` that fell short: what became of the press, whether it
/// may be sent again, and how the battle was left, by `answer` (its pause's judgement the one of the
/// after-press where one followed).
fn fell_short_text(agent_press: RealtimeAgentPress, answer: &RealtimeControlAnswer) -> String {
    let resumed = answer.resumed.as_deref();
    let press = match agent_press {
        RealtimeAgentPress::Sent => "the press was sent (never send it again)",
        RealtimeAgentPress::NotSent if resumed.is_some_and(RealtimeJudgement::saw_battle_run) => {
            "the press was refused before anything of it was sent (details.outcome says why)"
        }
        RealtimeAgentPress::NotSent => {
            "the press was not sent: its battle was not seen running after the resume"
        }
        RealtimeAgentPress::Uncertain => {
            "the press may have been sent: look at the screen before sending it again"
        }
    };
    let untouched =
        resumed.is_some_and(|resumed| !resumed.saw_battle_run() && resumed.presses == 0);
    let battle = if untouched {
        "nothing was pressed: the game is as the answer's image shows"
    } else {
        battle_text(answer.judgement.as_deref())
    };
    format!("{press}; {battle}")
}

/// How the last judgement of its pause left a battle, for a failure's message.
fn battle_text(judgement: Option<&RealtimeJudgement>) -> &'static str {
    match judgement.and_then(|judgement| judgement.verdict) {
        Some(RealtimeVerdict::Paused | RealtimeVerdict::AlreadyPaused) => {
            "the battle is paused again"
        }
        Some(RealtimeVerdict::NotInBattle) => "no battle is on any more",
        _ => {
            "the game may still run: look at the answer's image or the screen, then pause it with \
             realtime pause"
        }
    }
}
