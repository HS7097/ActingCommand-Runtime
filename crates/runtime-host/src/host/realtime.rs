// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S2 (`runtime-client` 33; the owner's direction that a takeover is normal or realtime,
//! the agent declaring which; the coordinator's rulings of 12-20): `RealtimeControl`, by which
//! whoever holds an application under a takeover declares the takeover realtime or normal, and
//! asks what a realtime takeover does after a press, to resume and to step. Realtime S3 (since
//! 0.12.182, `runtime-client` 35; the owner's direction that a realtime takeover pauses the battle
//! after every press) makes a realtime takeover judge the screen and press its pause and resume
//! clicks, under the request's own lease; its fix round 1 follows the coordinator's rulings of
//! 12-20 on S3 (cited below as S3 items).
//!
//! - **The hold.** Every action first reads the application's own pause: it must be of the
//!   request's `hold_reason`, byte for byte, and have a deadline (a tool's hold its request gave
//!   one; `contracts/scheduling-pause.md`, "Persistence and expiry"). Anything else is Denied
//!   `realtime_hold_missing` with the reason and the deadline found, before anything is read or
//!   written. The Runtime knows no reason's form; it compares the two as strings. A judgement reads
//!   it again after a step's wait and before every press (S3 item 9): a hold gone meanwhile stops
//!   it there.
//! - **The state** is the runtime fact `host.realtime_holds` (scope Runtime, a record list, source
//!   `runtime`), one row per application whose takeover is realtime, which only the Runtime writes:
//!   its alias, the hold's reason and deadline it was written under, its mode, its game, server and
//!   package and when it was declared. A row counts only while the application's pause is still
//!   that hold: the same reason and the same deadline. A hold that was resumed, displaced by a
//!   person's pause or lifted at its deadline leaves its row counting for nothing, and the next
//!   write drops it; nothing has to clean it up. A start restores the fact with every program fact
//!   and the hold with its deadline, so after a restart a row counts exactly when its hold came
//!   back with it. No state file is kept.
//! - **Declare realtime.** The application's game and server are its policy identity's (none:
//!   `invalid_application_identity`). The game root's `realtime.json` is read through its bound and
//!   checked by the contract crate's reader; the entry of the server names a package of the root's
//!   registry, which the kernel's metadata reader reads as the tools do, and the entry is held to
//!   it (`check_standard_pack_realtime_references`). No root, no file or no entry of the server is
//!   `realtime_declaration_absent`; a refused file, a package the registry does not list, one the
//!   reader refuses and every reference problem is `realtime_declaration_invalid`, its
//!   `realtime_problem` saying which. The package is then loaded for observation as a Lab
//!   operation loads one (the instance's template allowance and variants, the display layout rule
//!   its runs take), the targets of the entry's clicks among its explicit targets; one that does
//!   not load is `realtime_declaration_invalid` (`package_unreadable`). Then, under the pauses'
//!   persist gate, the hold is read again and the row written (with every row that no longer
//!   counts dropped), and (the coordinator's rulings of 12-20, item 2) the takeover is judged at
//!   once, as after a press. S3 item 5: the row stands when the request completes or ends
//!   `realtime_not_pressed` or `realtime_unconfirmed`, its answer on the receipt; any other failure
//!   (one whose receipt carries no answer) writes back the row the application had under the hold
//!   before the request, or none, so its mode is what it was.
//! - **Declare normal** drops the application's row, if it has one, the same way.
//! - **After a press** under a normal takeover is answered `normal` at once: no frame is captured,
//!   no lease taken, nothing recorded. `resume` and `step` under a normal takeover are Denied
//!   `realtime_not_declared`. Under a realtime takeover, after a press is the judgement of the
//!   pause, `resume` the judgement of the resume, and `step` both with a wait between them.
//!   Since 0.12.195 (`runtime-client` 42) `press` is both with the agent's own input between them
//!   ("A press in one action" below), and is refused under a normal takeover as they are.
//!
//! **The judgement.** Under a lease of its own the request reads frames one after another, the
//! first at once: each a capture transaction of the package's frame plan and one evaluation of
//! every page of the package, with the entry's clicks resolved on it, recorded as a Lab operation's
//! (`HostShared::capture_lab_operation_transaction`, `HostShared::evaluate_lab_frame_with_clicks`).
//! The frames begin the package's own sampling interval apart, start to start (its recognition's
//! target consensus interval, which the frame plan carries; S3 item 4), and on a later millisecond
//! of the Runtime's clock than the one before, so that time passes whatever the frames take. A
//! frame shows the paused pages of one set (with or without its battle pages), the battle pages of
//! one set, other pages of the package ("not in battle"), pages that tell no one reading apart (two
//! sets, or a set's page beside another), or nothing (no page, or an evaluation that was not
//! complete). It presses only on a frame that shows the set's page to press on and on which the
//! click resolves; never on a frame that shows nothing, is ambiguous or shows another page (the
//! coordinator's rulings of 12-20, items 1 and 7):
//!
//! | press  | paused page of S   | battle page of S    | another page    | ambiguous | nothing |
//! |--------|--------------------|---------------------|-----------------|-----------|---------|
//! | pause  | `already_paused`   | press S's pause     | `not_in_battle` | not press | look on |
//! | resume | press S's resume   | `already_running`   | `not_in_battle` | not press | look on |
//!
//! A click resolves where the one judgement of a click's box gives it one (S3 item 7: the kernel's
//! `realtime_target_box` with `RealtimeClick::presses_on`, which the tools' check reads too) and
//! its target passed on the frame; one that does not is not pressed (`target_missing`), and looking
//! goes on. A frame whose capture began before the set's `repress_after_ms` passed since the
//! application's last press of the same click, in this request or an earlier one (S3 item 2: kept
//! in memory by application with the package, never recorded), is not pressed on either
//! (`pressed_recently`). Looking ends at the entry's `settle_within_ms` (`realtime_not_pressed`,
//! `realtime_limit` `settle`). After a press the request looks for the page the click leads to
//! (S's paused page for a pause, S's battle page without a paused page for a resume), reading at
//! least one frame, until the set's `confirm_within_ms` after the last press
//! (`realtime_unconfirmed`, `confirm`); another page of the package there is `not_in_battle`; S's
//! page to press on again is pressed again under the same rules, within the set's `max_presses`.
//! The request's own bound, `RealtimeAction::judging_bound_ms` from its judging's start (S3 item
//! 3), ends looking or confirming where it is (`total`), and no press is sent past it.
//!
//! A step judges its resume without that confirmation, waits with no lock held (as a Lab
//! operation's sample waits) until the pause's first frame, begun early by the time this request's
//! first frame took to capture and judge, lands its press at `run_ms` after the resume's input and
//! the set's `resume_lead_ms` (or after the frame that found the battle running), and judges the
//! pause; while its own resume was pressed, the set's paused page there decides nothing until
//! `settle_within_ms` (S3 item 9), and still shown then it is the resume's `realtime_unconfirmed`.
//!
//! **A press in one action** (since 0.12.195, `runtime-client` 42; the owner's direction that
//! resuming a paused battle, the agent's press and pausing again are one action; the coordinator's
//! rulings of 12-27 on it). Under one lease `press` judges the resume with its confirmation, unlike a
//! step: the agent's input is sent only once the set's battle page was seen without its paused
//! page, or it could land on the pause menu. A battle seen running at the start is not resumed. It
//! then waits until the set's `resume_lead_ms` after the application's last resume passed, reads the
//! lease and the hold again, holds every point of the agent's input to the size of the frame that
//! showed the battle, sends the input as it was given on that frame (no capture comes between), and
//! judges the pause, at once or, with `run_ms`, so that its press lands that long after the input
//! returned. The answer's `agent_press` says what became of the input:
//!
//! | what happened | input | then | the request |
//! |---|---|---|---|
//! | not in battle at the start | `not_sent` | nothing more | completed, `resumed` `not_in_battle` |
//! | another page after the resume's press | `not_sent` | the pause judged, another page and the set's paused page deciding nothing before `settle_within_ms` | completed, `resumed` `not_in_battle`, or the pause's own shortfall |
//! | the resume not pressed | `not_sent` | nothing more | `realtime_not_pressed` (`resume`) |
//! | the resume not confirmed | `not_sent` | the pause judged, another page and the set's paused page deciding nothing before `settle_within_ms` | `realtime_unconfirmed` (`resume`) |
//! | the input refused, a point of it outside the frame, the lease or the hold gone before it | `not_sent` | the pause judged, where the lease and the hold still stand | `realtime_not_pressed` (`agent`, `input_refused`), `caused_by` the refusal |
//! | the input failed at its device | `uncertain` | nothing more: the lease ended with that failure | `realtime_unconfirmed` (`agent`), `caused_by` the failure |
//! | the pause could not be judged | `sent` | nothing more | `realtime_unconfirmed` (`agent`), `caused_by` the failure |
//! | the pause fell short | `sent` | nothing more | the pause's own shortfall, as after a press |
//! | the terminal record not written after a press | as it was | nothing more | its last press unconfirmed, `caused_by` that failure; a shortfall it had already stays, that failure its `secondary` |
//!
//! A device's failure is mostly fatal for its own work (every one of an emulator's input is) and
//! stops no Runtime: a press answers it as the table says, whatever its severity
//! ([`ends_request`]). A failure before anything was pressed (the resume's own click failing at its
//! device among them) and one that poisons the Runtime leave no answer. Such a receipt is read by
//! its state: Denied, nothing of the agent's input was sent; Failed, what became of it is not known,
//! and one that came once the input was handed to its device is always Failed ([`unanswered`]). The
//! resume's judgement ends at one judgement's bound of its own, so that the pause keeps its own; the
//! lease lasts the action's whole bound and the longest input's time.
//!
//! `not_pressed` and `unconfirmed` fail the request (`realtime_not_pressed`,
//! `realtime_unconfirmed`), its answer on the failed receipt; S3 item 1: once a judgement pressed,
//! any later failure of a capture, an evaluation, an input, the lease or the hold, and a lease that
//! could not be let go after it, ends it `realtime_unconfirmed` with that failure as its
//! `caused_by`, the answer (the presses and the frames read) on the receipt, so a press is never
//! lost; before any press a failure keeps its own code and nothing was done. A failure that stops
//! the Runtime stops it as every such failure does. The answer is also written as the request's
//! terminal record (`actingcommand.realtime-control.v1`, with the package judged by). The answer
//! lists a judgement's last frames, at most `MAX_REALTIME_JUDGEMENT_FRAMES`, and counts them all.
//! Nothing more is recorded of a judgement that fell short: no command record of the request, so
//! `realtime_not_pressed` and `realtime_unconfirmed` are in its receipt and its terminal record
//! alone. A handback resumes nothing: the game is left as it is (the coordinator's rulings of 12-20,
//! the second of the two items the owner had yet to settle); since 0.12.196 the action `hand_over`,
//! sent before a hand-back, does (`realtime/run_out.rs`), and since 0.12.197 the takeover's deadline
//! does as much by itself (`realtime/at_deadline.rs`).
//!
//! **The package in memory.** The loaded package is kept for the row it was loaded under, by
//! alias, and taken out for a request's time; a request of another row, a row written again, a
//! normal declaration and a missing hold drop it, and the next judgement loads it again from the
//! root (so after a restart), with the instance's settings of that moment: until then a change of
//! the instance's template allowance, variants or display rule does not reach it (Workflow #513 B1-4
//! fix round 1: a change of the instance's entry in one of those members is refused while its
//! takeover is realtime, `HostShared::realtime_takeover`). A load for a row
//! that does not find the package the row names (the declaration of its server now naming another,
//! or the package read declaring another id) refuses the judgement, `realtime_declaration_invalid`
//! (`package_changed`, S3 item 6): the agent declares again. It is a cache, never state; the last
//! press it keeps goes with the hold or a normal declaration.
//!
//! Every time and count of a realtime battle is its declaration's; the Runtime keeps none of its
//! own (the answer's bound of frames is the shape's, [`MAX_REALTIME_JUDGEMENT_FRAMES`], and the
//! request's bound the format's). Every failure ends this request alone; the Runtime and every
//! other application go on (a record the ledger cannot take stops the Runtime, as every record
//! does, and a failure that fences the instance leaves the lease to that fence, as a Lab
//! operation's does).

use super::lab_operation::{LabEvaluatedFrame, LabObservationTransaction, lab_selection_input};
use super::online_observation::observation_integrity_failure;
use super::policy_dispatch::SchedulingPauseTable;
use super::standard_pack::{GameRealtime, LabByFrame};
use super::*;
use crate::codes::{HostCode, RealtimeCode};
use actingcommand_contract::codes::{
    ContractLocation, RuntimeContractCode, SanitizationCode, SharedCode,
};
use actingcommand_contract::outcome::{CauseRelation, Outcome};
use actingcommand_contract::page_projection::Geometry;
use actingcommand_contract::{
    HolderId, InputFrameReference, LabOperationFrame, LabOperationSelection, MAX_INPUT_DURATION_MS,
    MAX_REALTIME_JUDGEMENT_FRAMES, PageObservationStatus, REALTIME_CONTROL_RECORD_SCHEMA,
    REALTIME_HOLDS_FACT_KEY, REALTIME_JUDGEMENT_BOUND_MS, RealtimeAction, RealtimeAgentPress,
    RealtimeClick, RealtimeControlAnswer, RealtimeControlRecord, RealtimeDeclarationView,
    RealtimeEvidence, RealtimeFrame, RealtimeJudgement, RealtimeLimit, RealtimeMode,
    RealtimePackage, RealtimePress, RealtimeProblem, RealtimeServer, RealtimeSetView,
    RealtimeShortfall, RealtimeVerdict, SchedulingPauseReason, StandardPackProblem,
    StandardPackRealtime, TAKEOVER_RUNNING_OUT_PAUSE_REASON,
    check_standard_pack_realtime_references, parse_standard_pack_realtime,
};
use actingcommand_execution_kernel::{PreparedPageObservation, canonical_page_anchor};

// Since 0.12.197: a realtime takeover whose deadline comes before anybody handed it over.
mod at_deadline;
// Since 0.12.196: a realtime takeover handed over with its battle on, and the looks at that battle
// while it runs out.
mod run_out;

#[cfg(test)]
pub(super) use run_out::HandOverHook;
#[cfg(test)]
pub(crate) use run_out::HandOverMoment;
pub(super) use run_out::{PendingRunOutLook, RunOutGivenWay, RunOutWatches};

/// The location of every outcome of the request.
const OPERATION: ContractLocation = ContractLocation::RealtimeControl;

/// The execution mode the package of a declaration's entry must have.
const RECOGNIZE_ONLY: &str = "recognize_only";

// The members of a row of `host.realtime_holds`.
const ROW_ALIAS: &str = "instance_alias";
const ROW_HOLD_REASON: &str = "hold_reason";
const ROW_HOLD_DUE: &str = "hold_due_unix_ms";
const ROW_MODE: &str = "mode";
const ROW_GAME: &str = "game";
const ROW_SERVER: &str = "server";
const ROW_PACKAGE: &str = "package_id";
const ROW_SINCE: &str = "since_unix_ms";
/// How many members a row has.
const ROW_MEMBERS: usize = 8;

/// The hold an action runs under: the application's own pause, of the request's reason, and its
/// deadline.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hold {
    reason: SchedulingPauseReason,
    due_unix_ms: u64,
}

/// The pause of an application as the pause table holds it now: its reason and, when it has one,
/// its deadline.
type SeenPause = Option<(SchedulingPauseReason, Option<u64>)>;

/// One row of `host.realtime_holds`, as this build writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HoldRow {
    instance_alias: String,
    hold: Hold,
    game: String,
    server: String,
    package_id: String,
    since_unix_ms: u64,
}

impl HoldRow {
    fn to_row(&self) -> BTreeMap<String, FactScalar> {
        let text = |value: &str| FactScalar::String(value.to_owned());
        BTreeMap::from([
            (ROW_ALIAS.to_owned(), text(self.instance_alias.as_str())),
            (ROW_HOLD_REASON.to_owned(), text(self.hold.reason.as_str())),
            (
                ROW_HOLD_DUE.to_owned(),
                FactScalar::TimestampMs(self.hold.due_unix_ms),
            ),
            (ROW_MODE.to_owned(), text(RealtimeMode::Realtime.as_str())),
            (ROW_GAME.to_owned(), text(self.game.as_str())),
            (ROW_SERVER.to_owned(), text(self.server.as_str())),
            (ROW_PACKAGE.to_owned(), text(self.package_id.as_str())),
            (
                ROW_SINCE.to_owned(),
                FactScalar::TimestampMs(self.since_unix_ms),
            ),
        ])
    }

    /// The row `row` is, when it is exactly a row this build writes.
    fn from_row(row: &BTreeMap<String, FactScalar>) -> Option<Self> {
        let text = |member: &str| match row.get(member) {
            Some(FactScalar::String(value)) => Some(value.clone()),
            _ => None,
        };
        let time = |member: &str| match row.get(member) {
            Some(FactScalar::TimestampMs(value)) => Some(*value),
            _ => None,
        };
        if row.len() != ROW_MEMBERS
            || text(ROW_MODE).as_deref() != Some(RealtimeMode::Realtime.as_str())
        {
            return None;
        }
        Some(Self {
            instance_alias: text(ROW_ALIAS)?,
            hold: Hold {
                reason: SchedulingPauseReason::new(text(ROW_HOLD_REASON)?).ok()?,
                due_unix_ms: time(ROW_HOLD_DUE)?,
            },
            game: text(ROW_GAME)?,
            server: text(ROW_SERVER)?,
            package_id: text(ROW_PACKAGE)?,
            since_unix_ms: time(ROW_SINCE)?,
        })
    }
}

/// The request a `RealtimeControl` serves: the request itself and as validated, the registration it
/// named its instance by before its package was read (since 0.12.205; `None` for a look of the
/// Runtime's own), the holder its own lease takes, and its connection.
#[derive(Clone, Copy)]
pub(super) struct RealtimeRequest<'a> {
    pub(super) original: &'a RuntimeRequest,
    pub(super) request: &'a ValidatedRuntimeRequest<'a>,
    pub(super) named: Option<&'a RegisteredInstance>,
    pub(super) holder_id: HolderId,
    pub(super) connection_id: ConnectionId,
}

/// Realtime S3: what a realtime takeover of one application judges by, kept in memory by alias
/// (`HostShared::realtime_observers`): the row it was loaded for, the entry of the application's
/// server, its package loaded for observation (and the id that package declares), the entry's
/// clicks in the order the evaluation resolves them (each set's pause, then its resume), and the
/// application's last press.
pub(super) struct RealtimeObserver {
    row: HoldRow,
    entry: RealtimeServer,
    observer: PreparedPageObservation,
    /// The id the loaded package declares, which the terminal record names (S3 item 6).
    package_id: String,
    /// Workflow #522 S5: what each frame settles by its own capture, as a Lab operation's does.
    by_frame: LabByFrame,
    clicks: Vec<RealtimeClick>,
    /// S3 item 2: the click of the application's last press under its hold and when that press's
    /// input returned, on the Runtime's clock, whichever request sent it; in memory only, going
    /// with the hold or a normal declaration.
    last_press: Option<(RealtimePress, u64)>,
}

/// The place of `set`'s `press` click among the entry's clicks; the agent's own input is none of
/// them.
fn click_index(set: usize, press: RealtimePress) -> Option<usize> {
    match press {
        RealtimePress::Pause => Some(set * 2),
        RealtimePress::Resume => Some(set * 2 + 1),
        RealtimePress::Agent => None,
    }
}

/// What a declaration was read as and held to: the place of `realtime.json`, the place of the
/// entry of the application's server in it, the entry, the directory of its package and the id
/// that package declares.
struct CheckedDeclaration {
    path: PathBuf,
    index: usize,
    entry: RealtimeServer,
    package_path: PathBuf,
    package_id: String,
}

/// The pause of `alias` in `table`: its reason and its deadline, when it has one.
fn seen_pause(table: &SchedulingPauseTable, alias: &str) -> SeenPause {
    table
        .instance_state(alias)
        .map(|state| (state.pause_reason, table.expiry_of(alias)))
}

/// The hold `seen` is for a request whose hold reason is `reason`: a pause of that reason with a
/// deadline; `None` for any other pause and for none.
fn hold_of(seen: &SeenPause, reason: &SchedulingPauseReason) -> Option<Hold> {
    match seen {
        Some((held, Some(due))) if held == reason => Some(Hold {
            reason: held.clone(),
            due_unix_ms: *due,
        }),
        _ => None,
    }
}

fn denied(error: RuntimeHostError) -> RequestFailure {
    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
}

/// `realtime_hold_missing`: `alias` is not held by the hold of `hold_reason`; `seen` is the pause
/// found, if any.
fn hold_missing(
    alias: &str,
    hold_reason: &SchedulingPauseReason,
    seen: &SeenPause,
) -> RequestFailure {
    denied(
        RuntimeHostError::request(
            RealtimeCode::HoldMissing,
            OPERATION,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_outcome_values(|outcome| {
            let outcome = outcome.alias(alias).hold_reason(hold_reason.as_str());
            match seen {
                None => outcome,
                Some((reason, None)) => outcome.pause_reason(reason.as_str()),
                Some((reason, Some(due))) => {
                    outcome.pause_reason(reason.as_str()).due_at_unix_ms(*due)
                }
            }
        }),
    )
}

/// `realtime_not_declared`: a `resume`, a `step` or a `press` of `alias`, whose takeover under `hold`
/// is normal (the contract's code since the Realtime S5 fix round: actinglab answers it too).
fn not_declared(alias: &str, hold: &Hold) -> RequestFailure {
    denied(
        RuntimeHostError::request(
            SharedCode::RealtimeNotDeclared,
            OPERATION,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_outcome_values(|outcome| outcome.alias(alias).hold_reason(hold.reason.as_str())),
    )
}

/// The answer of a takeover that is normal under its hold.
fn normal(alias: &str) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: alias.to_owned(),
        mode: RealtimeMode::Normal,
        declaration: None,
        judgement: None,
        resumed: None,
        ran_ms: None,
        agent_press: None,
        run_out: None,
    }
}

/// An answer the request completes with, recording nothing more.
fn completed(answer: RealtimeControlAnswer) -> OperationSuccess {
    OperationSuccess {
        state: RuntimeReceiptState::Completed,
        terminal: None,
        result: RuntimeResult::RealtimeControlled {
            answer: Box::new(answer),
        },
        failure_outcome: None,
    }
}

/// The word of `realtime_problem` for a problem the contract crate's check of the references
/// names; `file_invalid` for any other (the check names no other). Its tests read it too.
pub(crate) const fn reference_problem(problem: StandardPackProblem) -> RealtimeProblem {
    match problem {
        StandardPackProblem::PackageNotListed => RealtimeProblem::PackageNotListed,
        StandardPackProblem::RealtimeIdentityMismatch => RealtimeProblem::IdentityMismatch,
        StandardPackProblem::RealtimePackageIneligible => RealtimeProblem::PackageIneligible,
        StandardPackProblem::RealtimePageUnknown => RealtimeProblem::PageUnknown,
        StandardPackProblem::RealtimeTargetUnknown => RealtimeProblem::TargetUnknown,
        StandardPackProblem::RealtimeTargetBoxless => RealtimeProblem::TargetBoxless,
        StandardPackProblem::RealtimeClickOutside => RealtimeProblem::ClickOutside,
        _ => RealtimeProblem::FileInvalid,
    }
}

/// What a refusal of a declaration names: the application, its game and server and, when the game
/// root is there, the place of its `realtime.json`.
struct DeclarationPlace<'a> {
    alias: &'a str,
    game: &'a str,
    server: &'a str,
    path: Option<&'a Path>,
}

impl DeclarationPlace<'_> {
    fn values(&self, outcome: Outcome) -> Outcome {
        let outcome = outcome
            .alias(self.alias)
            .game(self.game)
            .server(self.server);
        match self.path {
            Some(path) => outcome.path(path),
            None => outcome,
        }
    }

    /// `realtime_declaration_absent`.
    fn absent(&self) -> RequestFailure {
        denied(
            RuntimeHostError::request(
                RealtimeCode::DeclarationAbsent,
                OPERATION,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_outcome_values(|outcome| self.values(outcome)),
        )
    }

    /// `realtime_declaration_invalid` for `problem` at `pointer`, with the contract crate's own
    /// word `word` where it named one and the entry's package `package_id` where the entry was
    /// read.
    fn invalid(
        &self,
        problem: RealtimeProblem,
        pointer: &str,
        word: Option<StandardPackProblem>,
        package_id: Option<&str>,
    ) -> RuntimeHostError {
        RuntimeHostError::request(
            RealtimeCode::DeclarationInvalid,
            OPERATION,
            RuntimeErrorCode::PackageInvalid,
        )
        .with_outcome_values(|outcome| {
            let outcome = self
                .values(outcome)
                .realtime_problem(problem)
                .json_pointer(pointer);
            let outcome = match word {
                Some(word) => outcome.standard_pack_problem(word),
                None => outcome,
            };
            match package_id {
                Some(package_id) => outcome.package_id(package_id),
                None => outcome,
            }
        })
    }
}

/// A pointer of the check of one entry, read as the entry's own (`/servers/0` is that entry's
/// place `index` in the file).
fn entry_pointer(pointer: &str, index: usize) -> String {
    match pointer.strip_prefix("/servers/0") {
        Some(rest) => format!("/servers/{index}{rest}"),
        None => pointer.to_owned(),
    }
}

impl HostShared {
    /// `RealtimeControl` (Realtime S2, S3): see the module's description. An alias no instance has
    /// is Denied `instance_unknown`.
    pub(super) fn realtime_control(
        &self,
        context: RealtimeRequest<'_>,
        instance_alias: &str,
        hold_reason: &SchedulingPauseReason,
        action: &RealtimeAction,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.require_physical_instance_alias(instance_alias)?;
        let hold = match self.require_takeover_hold(instance_alias, hold_reason) {
            Ok(hold) => hold,
            Err(missing) => {
                // The package kept for the takeover goes with its hold.
                self.drop_realtime_observer(instance_alias)?;
                return Err(missing);
            }
        };
        match action {
            RealtimeAction::Declare {
                mode: RealtimeMode::Realtime,
            } => self.declare_realtime(context, instance_alias, &hold, action),
            RealtimeAction::Declare {
                mode: RealtimeMode::Normal,
            } => {
                self.write_realtime_holds(instance_alias, &hold, None)?;
                self.drop_realtime_observer(instance_alias)?;
                Ok(completed(normal(instance_alias)))
            }
            RealtimeAction::AfterPress => match self.realtime_row(instance_alias, &hold)? {
                Some(row) => {
                    let declared = self.realtime_observer(instance_alias, &row)?;
                    let held = (instance_alias, &hold);
                    self.judged(context, held, declared, action, None)
                }
                None => Ok(completed(normal(instance_alias))),
            },
            RealtimeAction::Resume | RealtimeAction::Step { .. } | RealtimeAction::Press { .. } => {
                match self.realtime_row(instance_alias, &hold)? {
                    Some(row) => {
                        let declared = self.realtime_observer(instance_alias, &row)?;
                        let held = (instance_alias, &hold);
                        self.judged(context, held, declared, action, None)
                    }
                    None => Err(not_declared(instance_alias, &hold)),
                }
            }
            RealtimeAction::HandOver => match self.realtime_row(instance_alias, &hold)? {
                Some(row) => self.hand_over_realtime(context, (instance_alias, &hold), &row),
                None => Ok(completed(normal(instance_alias))),
            },
        }
    }

    /// The hold of `alias` a request names by `hold_reason` ([`Self::require_realtime_hold`]). Since
    /// 0.12.196 the Runtime's own pause under which a battle handed over runs out is nobody's
    /// takeover, so a request that names it is `realtime_hold_missing` too, with that pause found.
    fn require_takeover_hold(
        &self,
        alias: &str,
        hold_reason: &SchedulingPauseReason,
    ) -> Result<Hold, RequestFailure> {
        if hold_reason.as_str() == TAKEOVER_RUNNING_OUT_PAUSE_REASON {
            let seen = {
                let pauses = lock(&self.scheduling_pause, OPERATION)?;
                seen_pause(&pauses, alias)
            };
            return Err(hold_missing(alias, hold_reason, &seen));
        }
        self.require_realtime_hold(alias, hold_reason)
    }

    /// The hold of `alias` whose pause reason is `hold_reason`, read now; `realtime_hold_missing`
    /// when its pause is of another reason, has no deadline, or there is none.
    fn require_realtime_hold(
        &self,
        alias: &str,
        hold_reason: &SchedulingPauseReason,
    ) -> Result<Hold, RequestFailure> {
        let seen = {
            let pauses = lock(&self.scheduling_pause, OPERATION)?;
            seen_pause(&pauses, alias)
        };
        hold_of(&seen, hold_reason).ok_or_else(|| hold_missing(alias, hold_reason, &seen))
    }

    /// The rows of `host.realtime_holds`, none without the fact. A record this build does not
    /// write (not the Runtime's, not a record list, or a row of another shape) is Failed
    /// `invalid_runtime_state_fact`: the Runtime alone writes the fact.
    fn realtime_hold_rows(&self) -> Result<Vec<HoldRow>, RequestFailure> {
        let recorded = lock(&self.runtime_facts, OPERATION)?
            .get(&RuntimeFactScope::Runtime, REALTIME_HOLDS_FACT_KEY)
            .cloned();
        let Some(recorded) = recorded else {
            return Ok(Vec::new());
        };
        let rows = match &recorded.value {
            ContractFactValue::RecordList(rows) if recorded.source == OriginModule::Runtime => rows
                .iter()
                .map(HoldRow::from_row)
                .collect::<Option<Vec<_>>>(),
            _ => None,
        };
        rows.ok_or_else(|| {
            RequestFailure::request(
                RuntimeHostError::request(
                    SanitizationCode::InvalidRuntimeStateFact,
                    OPERATION,
                    RuntimeErrorCode::RuntimeUnavailable,
                )
                .with_native_detail(format!(
                    "fact_key={REALTIME_HOLDS_FACT_KEY}; a record this build does not write"
                )),
                RuntimeReceiptState::Failed,
                None,
            )
        })
    }

    /// The row of `alias` that counts under `hold`, when its takeover is realtime.
    fn realtime_row(&self, alias: &str, hold: &Hold) -> Result<Option<HoldRow>, RequestFailure> {
        Ok(self
            .realtime_hold_rows()?
            .into_iter()
            .find(|row| row.instance_alias == alias && row.hold == *hold))
    }

    /// Workflow #513 B1-4 fix round 1 (`instance_edit.rs`, "A realtime takeover"): the reason of the
    /// hold of the realtime takeover `alias` is under now, its pause and its row read as every action
    /// reads them; `None` when its takeover is normal, its hold has gone, or nobody took it over.
    pub(super) fn realtime_takeover(
        &self,
        alias: &str,
    ) -> Result<Option<SchedulingPauseReason>, RequestFailure> {
        Ok(self
            .realtime_takeover_until(alias)?
            .map(|(reason, _)| reason))
    }

    /// [`Self::realtime_takeover`] with that hold's deadline (since 0.12.197; `device_membership.rs`).
    /// The hold of a battle that runs out after a takeover (`run_out.rs`) is one as long as its row
    /// stands.
    pub(super) fn realtime_takeover_until(
        &self,
        alias: &str,
    ) -> Result<Option<(SchedulingPauseReason, u64)>, RequestFailure> {
        let seen = {
            let pauses = lock(&self.scheduling_pause, OPERATION)?;
            seen_pause(&pauses, alias)
        };
        let Some((reason, Some(due_unix_ms))) = seen else {
            return Ok(None);
        };
        Ok(self
            .realtime_row(
                alias,
                &Hold {
                    reason,
                    due_unix_ms,
                },
            )?
            .map(|row| (row.hold.reason, row.hold.due_unix_ms)))
    }

    /// Declares the takeover of `alias` under `hold` realtime: the declaration of its game and
    /// server read and held to its package, the package loaded, the row written, and the takeover
    /// judged at once (the coordinator's rulings of 12-20, item 2). S3 item 5: written first and
    /// written back when the request fails with no answer on its receipt; the application's last
    /// press under the hold (S3 item 2) carried over to the package loaded now.
    fn declare_realtime(
        &self,
        context: RealtimeRequest<'_>,
        alias: &str,
        hold: &Hold,
        action: &RealtimeAction,
    ) -> Result<OperationSuccess, RequestFailure> {
        let (game, server) = self.realtime_identity(alias)?;
        let checked = self.checked_declaration(alias, &game, &server)?;
        let row = HoldRow {
            instance_alias: alias.to_owned(),
            hold: hold.clone(),
            game: game.clone(),
            server: server.clone(),
            package_id: checked.entry.package_id.clone(),
            since_unix_ms: self.clock.sample()?.unix_ms,
        };
        let declaration = RealtimeDeclarationView {
            game,
            server,
            package_id: checked.entry.package_id.clone(),
            sets: checked
                .entry
                .sets
                .iter()
                .map(|set| RealtimeSetView {
                    id: set.id.clone(),
                    operable_while_paused: set.operable_while_paused,
                    resume_lead_ms: set.resume_lead_ms,
                })
                .collect(),
        };
        // Loaded before anything is written: a package that does not load refuses the declaration.
        let mut declared = self.load_realtime_observer(alias, &row, checked)?;
        // S3 item 5: the row the application had under the hold before, which a failure that
        // carries no answer writes back.
        let before = self.realtime_row(alias, hold)?;
        let kept = lock(&self.realtime_observers, OPERATION)?.remove(alias);
        if let Err(failure) = self.write_realtime_holds(alias, hold, Some(row)) {
            if let Some(kept) = kept {
                self.keep_realtime_observer(alias, kept)?;
            }
            return Err(failure);
        }
        declared.last_press = kept
            .filter(|kept| kept.row.hold == *hold)
            .and_then(|kept| kept.last_press);
        match self.judged(context, (alias, hold), declared, action, Some(declaration)) {
            Ok(answered) => Ok(answered),
            Err(failure) => Err(self.declaration_written_back(alias, hold, before, failure)),
        }
    }

    /// S3 item 5: a realtime declaration that failed with no answer on its receipt, the row
    /// `before` written back (none: the application's row dropped), so the takeover's mode is what
    /// it was before the request. Nothing is written after a failure that stops the Runtime; a hold
    /// gone meanwhile leaves no row counting, so nothing has to be written back; a write back that
    /// fails is the failure's cleanup failure.
    fn declaration_written_back(
        &self,
        alias: &str,
        hold: &Hold,
        before: Option<HoldRow>,
        failure: RequestFailure,
    ) -> RequestFailure {
        if stops_runtime(&failure) {
            return failure;
        }
        match self.write_realtime_holds(alias, hold, before) {
            Ok(()) => failure,
            Err(written) if written.error.code() == RealtimeCode::HoldMissing.as_str() => failure,
            Err(written) => failure.with_cleanup_failure(*written.error),
        }
    }

    /// The declaration of `game` and `server` read from the game root and held to the package its
    /// entry names, as the tools' check holds it, for the application `alias`.
    fn checked_declaration(
        &self,
        alias: &str,
        game: &str,
        server: &str,
    ) -> Result<CheckedDeclaration, RequestFailure> {
        let (path, directory, registry, bytes) = match self.read_game_realtime(game)? {
            GameRealtime::Absent { path } => {
                return Err(DeclarationPlace {
                    alias,
                    game,
                    server,
                    path: path.as_deref(),
                }
                .absent());
            }
            GameRealtime::Read {
                path,
                directory,
                registry,
                bytes,
            } => (path, directory, registry, bytes),
        };
        let place = DeclarationPlace {
            alias,
            game,
            server,
            path: Some(path.as_path()),
        };
        let declared = parse_standard_pack_realtime(&bytes, game).map_err(|issues| {
            let first = issues.first();
            denied(place.invalid(
                RealtimeProblem::FileInvalid,
                first.map_or("", |issue| issue.pointer.as_str()),
                first.map(|issue| issue.problem),
                None,
            ))
        })?;
        let Some((index, entry)) = declared
            .servers
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.server == server)
        else {
            return Err(place.absent());
        };
        let at_package = format!("/servers/{index}/package_id");
        let package_id = entry.package_id.as_str();
        let Some(listed) = registry.get(package_id) else {
            return Err(denied(place.invalid(
                RealtimeProblem::PackageNotListed,
                &at_package,
                Some(StandardPackProblem::PackageNotListed),
                Some(package_id),
            )));
        };
        // The package as the tools' check reads it: the kernel's metadata reader, nothing admitted.
        let package_path = directory.join(&listed.directory);
        let deadline = Instant::now()
            + Duration::from_millis(ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS);
        let described =
            PreparedContainedTask::describe_navigation_path(alias, &package_path, deadline)
                .map_err(|error| {
                    denied(
                        place
                            .invalid(
                                RealtimeProblem::PackageUnreadable,
                                &at_package,
                                None,
                                Some(package_id),
                            )
                            .with_native_detail(format!("{}: {error}", package_path.display())),
                    )
                })?;
        let descriptor = described.descriptor();
        let package = RealtimePackage {
            listed_server: listed.server.clone(),
            game: descriptor.game().to_owned(),
            server: descriptor.server().to_owned(),
            recognize_only: descriptor.execution_mode() == RECOGNIZE_ONLY,
            base: descriptor.resolution(),
            pages: described.page_ids().clone(),
            targets: described.recognition_targets().clone(),
            sample_frames: described.target_sample_frames(),
            reads_models: !described.recognition_models().is_empty(),
        };
        // The entry alone is held to its package; the file's other servers are their own.
        let single = StandardPackRealtime {
            game: declared.game.clone(),
            servers: vec![entry.clone()],
        };
        let packages = BTreeMap::from([(package_id.to_owned(), package)]);
        if let Some(issue) = check_standard_pack_realtime_references(&single, &packages)
            .into_iter()
            .next()
        {
            return Err(denied(place.invalid(
                reference_problem(issue.problem),
                &entry_pointer(&issue.pointer, index),
                Some(issue.problem),
                Some(package_id),
            )));
        }
        Ok(CheckedDeclaration {
            index,
            entry: entry.clone(),
            package_path,
            package_id: descriptor.package_id().to_owned(),
            path,
        })
    }

    /// Realtime S3: the entry's package of `checked` loaded for observation as a Lab operation
    /// loads one (the instance's template allowance and variants, the display layout rule a run of
    /// the instance maps its frames under), the targets of the entry's clicks among its explicit
    /// targets, kept for `row`. One that does not load refuses the declaration:
    /// `realtime_declaration_invalid` (`package_unreadable`), the kernel's refusal in the detail.
    fn load_realtime_observer(
        &self,
        alias: &str,
        row: &HoldRow,
        checked: CheckedDeclaration,
    ) -> Result<RealtimeObserver, RequestFailure> {
        let CheckedDeclaration {
            path,
            index,
            entry,
            package_path,
            package_id,
        } = checked;
        let place = DeclarationPlace {
            alias,
            game: &row.game,
            server: &row.server,
            path: Some(path.as_path()),
        };
        let at_package = format!("/servers/{index}/package_id");
        let clicks = entry
            .sets
            .iter()
            .flat_map(|set| [set.pause.clone(), set.resume.clone()])
            .collect::<Vec<_>>();
        let targets = clicks
            .iter()
            .filter_map(RealtimeClick::target_id)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let deadline = Instant::now()
            + Duration::from_millis(ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS);
        // #479 TPL-ALLOW, Workflow #392 DA-V: under the instance's template allowance and variants,
        // as its runs judge.
        let templates = self.instance_templates(alias).map_err(denied)?;
        let provider = self.execution().map_err(denied)?.vision_provider();
        let loaded =
            PreparedPageObservation::load_path(alias, &package_path, &targets, provider, deadline)
                .map_err(|error| {
                    denied(
                        place
                            .invalid(
                                RealtimeProblem::PackageUnreadable,
                                &at_package,
                                None,
                                Some(entry.package_id.as_str()),
                            )
                            .with_native_detail(format!("{}: {error}", package_path.display())),
                    )
                })?;
        let observer = templates.observation(loaded);
        // Workflow #392 DA-2b-C1: the display layout rule a run of the instance maps its frames
        // under, settled now as a Lab operation settles it.
        let display = self
            .lab_display_layout(
                alias,
                (observer.game(), observer.server()),
                observer.base(),
                deadline,
            )
            .map_err(denied)?;
        Ok(RealtimeObserver {
            row: row.clone(),
            observer: observer.with_display_layout(display.layout, display.safe_insets),
            package_id,
            by_frame: display.by_frame,
            entry,
            clicks,
            last_press: None,
        })
    }

    /// The package `alias`'s realtime takeover under `row` judges by: the one kept for that row,
    /// else the declaration read, held to its package and loaded again, with the last press kept
    /// under the same hold (S3 item 2). S3 item 6: the package loaded again must be the row's, the
    /// one the declaration of its server names now and the id the package read declares, else the
    /// judgement is refused, `realtime_declaration_invalid` (`package_changed`, the package named
    /// now), and the agent declares again. On a refusal the package kept stays kept.
    fn realtime_observer(
        &self,
        alias: &str,
        row: &HoldRow,
    ) -> Result<RealtimeObserver, RequestFailure> {
        let kept = match lock(&self.realtime_observers, OPERATION)?.remove(alias) {
            Some(kept) if kept.row == *row => return Ok(kept),
            other => other,
        };
        let last_press = kept
            .as_ref()
            .filter(|kept| kept.row.hold == row.hold)
            .and_then(|kept| kept.last_press);
        match self.reloaded_observer(alias, row) {
            Ok(mut loaded) => {
                loaded.last_press = last_press;
                Ok(loaded)
            }
            Err(failure) => {
                if let Some(kept) = kept {
                    self.keep_realtime_observer(alias, kept)?;
                }
                Err(failure)
            }
        }
    }

    /// The package of `row` read, held and loaded again from the game root (S3 item 6: refused
    /// `package_changed` when it is not the row's).
    fn reloaded_observer(
        &self,
        alias: &str,
        row: &HoldRow,
    ) -> Result<RealtimeObserver, RequestFailure> {
        let checked = self.checked_declaration(alias, &row.game, &row.server)?;
        if checked.entry.package_id != row.package_id || checked.package_id != row.package_id {
            let place = DeclarationPlace {
                alias,
                game: &row.game,
                server: &row.server,
                path: Some(checked.path.as_path()),
            };
            return Err(denied(
                place
                    .invalid(
                        RealtimeProblem::PackageChanged,
                        &format!("/servers/{}/package_id", checked.index),
                        None,
                        Some(checked.entry.package_id.as_str()),
                    )
                    .with_native_detail(format!(
                        "the row names {}; the declaration names {}, whose package declares {}",
                        row.package_id, checked.entry.package_id, checked.package_id
                    )),
            ));
        }
        self.load_realtime_observer(alias, row, checked)
    }

    /// Keeps `declared` for `alias`'s next judgement.
    fn keep_realtime_observer(
        &self,
        alias: &str,
        declared: RealtimeObserver,
    ) -> Result<(), RequestFailure> {
        lock(&self.realtime_observers, OPERATION)?.insert(alias.to_owned(), declared);
        Ok(())
    }

    /// Drops the package kept for `alias`, if any.
    fn drop_realtime_observer(&self, alias: &str) -> Result<(), RequestFailure> {
        lock(&self.realtime_observers, OPERATION)?.remove(alias);
        Ok(())
    }

    /// The game and the server of `alias`'s policy identity; `invalid_application_identity` when
    /// the configuration gives it none.
    fn realtime_identity(&self, alias: &str) -> Result<(String, String), RequestFailure> {
        let identity = lock(&self.policy_inputs, OPERATION)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .instance_identities()
                    .find(|identity| identity.instance_id == alias)
                    .map(|identity| (identity.game_id.to_owned(), identity.server_id.to_owned()))
            });
        identity.ok_or_else(|| {
            denied(
                RuntimeHostError::request(
                    HostCode::InvalidApplicationIdentity,
                    OPERATION,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.alias(alias))
                .with_native_detail(format!(
                    "instance_alias={alias}; the configuration gives it no game and server"
                )),
            )
        })
    }

    /// Writes `host.realtime_holds` under the pauses' persist gate: the hold of `alias` read again
    /// (one that is no longer `hold` is `realtime_hold_missing`, and nothing is written), every
    /// row that no longer counts dropped, `alias`'s row replaced by `row` (or dropped without one).
    /// Nothing is recorded when no row changes. A record the fact store refuses fails this request
    /// with the store's code; one the ledger cannot take stops the Runtime, as every record does.
    /// Realtime S3: the packages kept for the applications whose rows were dropped go with them.
    fn write_realtime_holds(
        &self,
        alias: &str,
        hold: &Hold,
        row: Option<HoldRow>,
    ) -> Result<(), RequestFailure> {
        let _persist = lock(&self.scheduling_pause_persist_gate, OPERATION)?;
        self.write_realtime_holds_under_gate(alias, hold, row)
    }

    /// [`Self::write_realtime_holds`] by a caller that holds the pauses' persist gate.
    fn write_realtime_holds_under_gate(
        &self,
        alias: &str,
        hold: &Hold,
        row: Option<HoldRow>,
    ) -> Result<(), RequestFailure> {
        let rows = self.realtime_hold_rows()?;
        // By alias: one row per application, in the order of their aliases.
        let (seen, mut by_alias) = {
            let table = lock(&self.scheduling_pause, OPERATION)?;
            let kept = rows
                .iter()
                .filter(|kept| {
                    kept.instance_alias != alias
                        && hold_of(&seen_pause(&table, &kept.instance_alias), &kept.hold.reason)
                            .as_ref()
                            == Some(&kept.hold)
                })
                .map(|kept| (kept.instance_alias.clone(), kept.clone()))
                .collect::<BTreeMap<_, _>>();
            (seen_pause(&table, alias), kept)
        };
        if hold_of(&seen, &hold.reason).as_ref() != Some(hold) {
            return Err(hold_missing(alias, &hold.reason, &seen));
        }
        if let Some(row) = row {
            by_alias.insert(row.instance_alias.clone(), row);
        }
        lock(&self.realtime_observers, OPERATION)?
            .retain(|kept, _| kept == alias || by_alias.contains_key(kept));
        let next = by_alias.into_values().collect::<Vec<_>>();
        if next == rows {
            return Ok(());
        }
        #[cfg(test)]
        if self
            .realtime_row_refusal_for_test
            .swap(false, Ordering::AcqRel)
        {
            return Err(refused_write_for_test());
        }
        let now = self.clock.sample()?.unix_ms;
        let previous = lock(&self.runtime_facts, OPERATION)?
            .get(&RuntimeFactScope::Runtime, REALTIME_HOLDS_FACT_KEY)
            .map(|record| record.observed_at_unix_ms);
        let observed_at_unix_ms =
            previous.map_or(now, |previous| now.max(previous.saturating_add(1)));
        self.record_runtime_fact_with_event(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: REALTIME_HOLDS_FACT_KEY.to_owned(),
            value: ContractFactValue::RecordList(next.iter().map(HoldRow::to_row).collect()),
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .map(|_| ())
        .map_err(|error| {
            if error.is_fatal() {
                RequestFailure::poison_without_terminal(error)
            } else {
                RequestFailure::request(error, RuntimeReceiptState::Failed, None)
            }
        })
    }

    /// Realtime S3: the judgement `action` asks of `alias`'s realtime takeover under `hold`, by
    /// `declared`, under a lease of the request's own: its answer (with `declaration` for a
    /// declaration), written as the request's terminal record with the package judged by once the
    /// lease was let go; a judgement that fell short fails the request with its code, the answer on
    /// the failed receipt, and a failure after a press is that code's `caused_by` (S3 item 1). The
    /// package goes back to memory whatever the end. Since 0.12.195 a press in one action whose
    /// record cannot be written answers all the same ([`unrecorded`]).
    fn judged(
        &self,
        context: RealtimeRequest<'_>,
        (alias, hold): (&str, &Hold),
        mut declared: RealtimeObserver,
        action: &RealtimeAction,
        declaration: Option<RealtimeDeclarationView>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let judged = self.judged_under_lease(context, (alias, hold), &mut declared, action);
        let package_id = declared.package_id.clone();
        self.keep_realtime_observer(alias, declared)?;
        let LeaseJudged {
            judgements,
            instance_id,
            lease_id,
            fault,
            ..
        } = judged?;
        let answer = judgements.into_answer(alias, declaration);
        let failure = judged_failure(&answer, fault)?;
        self.recorded(
            context,
            (instance_id, lease_id, package_id),
            action,
            answer,
            failure.map(|error| error.receipt_outcome()),
        )
    }

    /// The end of a request that judged: `answer` written as its terminal record, with the application
    /// and the package it judged by, under the lease it judged under; `failure_outcome` tops its
    /// receipt where the answer fell short, and since 0.12.196 is the warning of a hand-over that
    /// replaced the holds with something short of it. A press in one action whose record cannot be
    /// written answers all the same, and so does such a hand-over, which the daemon's log then says too
    /// ([`unrecorded`]).
    fn recorded(
        &self,
        context: RealtimeRequest<'_>,
        (instance_id, lease_id, package_id): (InstanceId, LeaseId, String),
        action: &RealtimeAction,
        answer: RealtimeControlAnswer,
        mut failure_outcome: Option<Outcome>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let record = RealtimeControlRecord {
            schema_version: REALTIME_CONTROL_RECORD_SCHEMA.to_owned(),
            request_id: context.original.request_id(),
            instance_id,
            action: action.clone(),
            package_id,
            answer,
        };
        let written = self.persist_realtime_record(context, &record, lease_id);
        let mut answer = record.answer;
        let recorded = match written {
            Ok(recorded) => Some(recorded),
            Err(unwritten) => {
                let (kept, failed) = unrecorded(action, answer, failure_outcome, unwritten)?;
                if kept.run_out.is_some() {
                    self.fatal.report_warning(&failed);
                }
                answer = kept;
                failure_outcome = Some(failed);
                None
            }
        };
        Ok(OperationSuccess {
            state: if answer.fell_short() {
                RuntimeReceiptState::Failed
            } else {
                RuntimeReceiptState::Completed
            },
            terminal: recorded,
            result: RuntimeResult::RealtimeControlled {
                answer: Box::new(answer),
            },
            failure_outcome,
        })
    }

    /// Writes `record`, the request's terminal record, under the lease it judged under; answers the
    /// event that verified it.
    fn persist_realtime_record(
        &self,
        context: RealtimeRequest<'_>,
        record: &RealtimeControlRecord,
        lease_id: LeaseId,
    ) -> Result<TerminalEvent, RequestFailure> {
        #[cfg(test)]
        if self
            .realtime_record_refusal_for_test
            .swap(false, Ordering::AcqRel)
        {
            return Err(refused_write_for_test());
        }
        let bytes = serde_json::to_vec(record)
            .map_err(|_| observation_integrity_failure(HostCode::LabTerminalEncodeFailed))?;
        let (_, verified) = self.persist_observation_artifact(
            &bytes,
            context.request.artifact_links(),
            context
                .request
                .event_links(Some(record.instance_id), Some(lease_id), None),
        )?;
        Ok(terminal(&verified))
    }

    /// The lease, the judgements and the lease let go: a failure of the judgement before any press
    /// is the request's with its own code, a failure to let the lease go after it its cleanup. S3
    /// item 1: a failure after a press comes with the judgements, which it ended unconfirmed, and so
    /// does a lease that could not be let go once a judgement pressed (the last press then
    /// unconfirmed); a failure that stops the Runtime never does ([`ends_request`]).
    fn judged_under_lease(
        &self,
        context: RealtimeRequest<'_>,
        (alias, hold): (&str, &Hold),
        declared: &mut RealtimeObserver,
        action: &RealtimeAction,
    ) -> Result<LeaseJudged, RequestFailure> {
        let resolved = self.resolve_instance(alias)?;
        let (instance_id, provenance) = (resolved.instance_id(), resolved.provenance());
        // Since 0.12.195: a press may judge longer than the scheduler's own lease time (two whole
        // judgements, the agent's own input and its time between them), and it takes one lease; every
        // other action keeps the scheduler's.
        let lease_ttl_ms = match action {
            RealtimeAction::Press { .. } => Some(
                action
                    .judging_bound_ms()
                    .saturating_add(MAX_INPUT_DURATION_MS),
            ),
            _ => None,
        };
        let lease = self.acquire_lease(RuntimeLeaseAcquisition {
            request: context.request,
            request_id: context.original.request_id(),
            instance_alias: alias,
            named: context.named,
            holder_id: context.holder_id,
            connection_id: context.connection_id,
            run_links: None,
            lease_ttl_ms,
            kind: ClaimKind::LabOperation,
        })?;
        let RuntimeResult::LeaseGranted { token } = lease.result else {
            return Err(observation_integrity_failure(
                HostCode::LabOperationLeaseResultInvalid,
            ));
        };
        let OnLease { judged, fault, ran } = self.judged_on_lease(
            context,
            (alias, hold),
            (&token, provenance),
            declared,
            action,
        );
        let ended = judged
            .as_ref()
            .is_err_and(|failure| ends_request(action, failure));
        let released = if ended {
            Ok(())
        } else {
            self.release_realtime_lease(context, &token)
        };
        let lease_id = token.lease_id();
        match (judged, released) {
            (Ok(judgements), Ok(())) => Ok(LeaseJudged {
                judgements,
                instance_id,
                lease_id,
                fault,
                ran,
            }),
            (Ok(mut judgements), Err(cleanup))
                if judgements.pressed() && !ends_request(action, &cleanup) =>
            {
                judgements.unconfirm_last_press();
                let fault = match fault {
                    Some(fault) => followed_by(fault, &cleanup),
                    None => cleanup,
                };
                Ok(LeaseJudged {
                    judgements,
                    instance_id,
                    lease_id,
                    fault: Some(fault),
                    ran,
                })
            }
            (Ok(judgements), Err(cleanup)) if judgements.agent_input_left() => {
                Err(unanswered(cleanup))
            }
            (Ok(_), Err(cleanup)) => Err(cleanup),
            (Err(failure), Ok(())) => Err(failure),
            (Err(failure), Err(cleanup)) => Err(failure.with_cleanup_failure(*cleanup.error)),
        }
    }

    /// The judging of `action` for `alias` under `hold`, by `declared`, on the lease of `token`, which its
    /// caller took and lets go: a request's own ([`Self::judged_under_lease`]) or, since 0.12.197, the
    /// key of the claim that ends a hold at its deadline (`realtime/at_deadline.rs`).
    fn judged_on_lease(
        &self,
        context: RealtimeRequest<'_>,
        (alias, hold): (&str, &Hold),
        (token, provenance): (&LeaseToken, ExecutionBackendProvenance),
        declared: &mut RealtimeObserver,
        action: &RealtimeAction,
    ) -> OnLease {
        let mut judging = Judging {
            host: self,
            action,
            context,
            alias,
            hold,
            token,
            instance_id: token.instance_id(),
            provenance,
            declared,
            first_round_ms: None,
            bound_at: 0,
            last_round_begun: None,
            fault: None,
        };
        let judged = judging.run();
        let fault = judging.fault.take();
        let ran = judged.as_ref().is_ok_and(Judgements::saw_battle_run);
        OnLease { judged, fault, ran }
    }

    /// Lets the request's lease go, as a Lab operation's end does. Not asked where the judgement
    /// failed in a way that stops the Runtime or fences the instance ([`ends_request`]), which leaves
    /// the lease to that fence.
    fn release_realtime_lease(
        &self,
        context: RealtimeRequest<'_>,
        token: &LeaseToken,
    ) -> Result<(), RequestFailure> {
        let still_owned = lock(&self.scheduler, OPERATION)?
            .active_tokens()
            .iter()
            .any(|active| active == token);
        if still_owned {
            self.release_lease(
                context.request,
                context.original.request_id(),
                token,
                context.connection_id,
                None,
            )?;
        }
        Ok(())
    }
}

/// Whether `failure` stops the Runtime (it poisons it, or its error is fatal): such a failure is
/// answered as itself, never as a judgement, and nothing more is written after it.
fn stops_runtime(failure: &RequestFailure) -> bool {
    failure.poison_runtime || failure.error.is_fatal()
}

/// Whether `failure` ends a request of `action` as itself, never as a judgement: for every action but
/// a press in one action and a hand-over, one that [`stops_runtime`]. Since 0.12.195 these two read the
/// severity of a device's failure as what it is, its own work's alone (an emulator's input and capture
/// fail so): a press answers it with what became of the agent's input, and a hand-over goes on to
/// replace the holds once its resume was pressed; only a failure that poisons the Runtime ends them,
/// and one whose outcome the catalog calls fatal, which no shortfall's code can carry as its cause.
fn ends_request(action: &RealtimeAction, failure: &RequestFailure) -> bool {
    match action {
        RealtimeAction::Press { .. } | RealtimeAction::HandOver => {
            failure.poison_runtime || failure.error.outcome().holds_fatal()
        }
        _ => stops_runtime(failure),
    }
}

/// Since 0.12.195: `failure`, which ends a press whose agent's input was handed to its device and
/// carries no answer to say so: Failed, whose reading is that nothing is known of the input, never
/// Denied, whose reading is that nothing of it was sent.
fn unanswered(mut failure: RequestFailure) -> RequestFailure {
    failure.state = RuntimeReceiptState::Failed;
    failure
}

/// `first` with `later`, a failure that came after it in the same request, as its cleanup's: the first
/// one leads, however severe the later one was.
fn followed_by(mut first: RequestFailure, later: &RequestFailure) -> RequestFailure {
    let error = first
        .error
        .as_ref()
        .clone()
        .with_related_failure("cleanup", &later.error);
    first.error = Box::new(error);
    first
}

/// Since 0.12.195: the answer of a request whose terminal record could not be written, `unwritten`
/// saying why, with the failure it then ends on, `failure` where it fell short already. What a press
/// in one action sent is never lost: its answer goes out without the record, a shortfall it had kept
/// with `unwritten` beside it, else its last press ended unconfirmed by `unwritten`, as by a lease
/// that could not be let go. A hand-over that replaced the holds has done all it does: its answer goes
/// out too, completed, with the warning `realtime_hand_over_unrecorded` caused by `unwritten`, beside
/// the one it had. A press that pressed nothing, and every other action, fails with `unwritten`
/// itself; a hand-over that replaced nothing, which may have pressed, always Failed ([`unanswered`]).
fn unrecorded(
    action: &RealtimeAction,
    answer: RealtimeControlAnswer,
    failure: Option<Outcome>,
    unwritten: RequestFailure,
) -> Result<(RealtimeControlAnswer, Outcome), RequestFailure> {
    match (action, &answer.run_out) {
        (RealtimeAction::Press { .. }, _) | (RealtimeAction::HandOver, Some(_)) => {}
        (RealtimeAction::HandOver, None) => return Err(unanswered(unwritten)),
        _ => return Err(unwritten),
    }
    if ends_request(action, &unwritten) {
        return Err(unanswered(unwritten));
    }
    let cause = unwritten.error.outcome();
    if let Some(run_out) = &answer.run_out {
        let warning = Outcome::new(RealtimeCode::HandOverUnrecorded)
            .alias(answer.instance_alias.as_str())
            .due_at_unix_ms(run_out.expires_at_unix_ms)
            .caused_by(cause);
        let warning = match failure {
            Some(first) => first.link(CauseRelation::Secondary, warning),
            None => warning,
        };
        return Ok((answer, warning));
    }
    if let Some(failure) = failure {
        return Ok((answer, failure.link(CauseRelation::Secondary, cause)));
    }
    let alias = answer.instance_alias.clone();
    let mut judgements = Judgements::of_answer(answer);
    judgements.unconfirm_last_press();
    let answer = judgements.into_answer(&alias, None);
    match shortfall_error(&answer) {
        Some(error) => Ok((answer, error.with_caused_by(cause).receipt_outcome())),
        None => Err(unwritten),
    }
}

/// Since 0.12.195: whether every point `input` touches lies on `frame`, the frame it is sent on.
fn on_frame(input: &InputAction, frame: &InputFrameReference) -> bool {
    let on = |x: i32, y: i32| {
        u32::try_from(x).is_ok_and(|x| x < frame.width)
            && u32::try_from(y).is_ok_and(|y| y < frame.height)
    };
    match input {
        InputAction::Tap { x, y } | InputAction::LongTap { x, y, .. } => on(*x, *y),
        InputAction::Swipe { x1, y1, x2, y2, .. } => on(*x1, *y1) && on(*x2, *y2),
        _ => true,
    }
}

/// What `answer` fails with, if it does ([`shortfall_error`]). S3 item 1: `fault`, a failure after a
/// press, is the cause of the shortfall it ended; one with no shortfall to carry it (none is made so)
/// fails the request with its own code.
fn judged_failure(
    answer: &RealtimeControlAnswer,
    fault: Option<RequestFailure>,
) -> Result<Option<RuntimeHostError>, RequestFailure> {
    match (shortfall_error(answer), fault) {
        (Some(error), Some(fault)) => Ok(Some(error.with_caused_by(fault.error.outcome()))),
        (Some(error), None) => Ok(Some(error)),
        (None, Some(fault)) => Err(fault),
        (None, None) => Ok(None),
    }
}

/// The failure of an answer whose judgement fell short: `realtime_not_pressed` or
/// `realtime_unconfirmed` of that judgement (a step's resume before its pause), with every frame
/// it read counted and the bound that ended it, where one did; `None` for an answer that did not
/// fall short. Since 0.12.195 the agent's own input of a press comes between the two
/// ([`agent_press_error`]).
fn shortfall_error(answer: &RealtimeControlAnswer) -> Option<RuntimeHostError> {
    let resume_fell_short = answer
        .resumed
        .as_deref()
        .is_some_and(RealtimeJudgement::fell_short);
    if !resume_fell_short && answer.agent_press_fell_short() {
        return agent_press_error(answer);
    }
    let judged = [&answer.resumed, &answer.judgement]
        .into_iter()
        .flatten()
        .find(|judged| judged.fell_short())?;
    let alias = answer.instance_alias.as_str();
    let shortfall = judged.shortfall?;
    let limited = |outcome: Outcome| match shortfall.limit() {
        Some(limit) => outcome.realtime_limit(limit),
        None => outcome,
    };
    let set = |outcome: Outcome| match judged.set_id.as_deref() {
        Some(set_id) => outcome.realtime_set(set_id),
        None => outcome,
    };
    let error = match shortfall {
        RealtimeShortfall::NotPressed { evidence, .. } => RuntimeHostError::request(
            RealtimeCode::NotPressed,
            OPERATION,
            RuntimeErrorCode::RecognitionFailed,
        )
        .with_outcome_values(|outcome| {
            limited(set(outcome
                .alias(alias)
                .realtime_press(judged.press)
                .realtime_evidence(evidence)
                .captures(judged.captures)
                .waited_ms(judged.waited_ms)))
        }),
        RealtimeShortfall::Unconfirmed { .. } => RuntimeHostError::request(
            RealtimeCode::Unconfirmed,
            OPERATION,
            RuntimeErrorCode::RecognitionFailed,
        )
        .with_outcome_values(|outcome| {
            limited(set(outcome
                .alias(alias)
                .realtime_press(judged.press)
                .presses(judged.presses)
                .captures(judged.captures)
                .waited_ms(judged.waited_ms)))
        }),
    };
    Some(error)
}

/// Since 0.12.195: the failure of a press whose agent's own input fell short, both of
/// `realtime_press` `agent`, with the set, the frames and the time of the resume before it, which saw
/// the battle run: `realtime_not_pressed` (`input_refused`) where nothing of it was sent,
/// `realtime_unconfirmed` where it was sent or may have been. `presses` counts it only where its
/// input returned, as a judgement counts its own.
fn agent_press_error(answer: &RealtimeControlAnswer) -> Option<RuntimeHostError> {
    let press = answer.agent_press?;
    let resumed = answer.resumed.as_deref()?;
    let values = |outcome: Outcome| {
        let outcome = outcome
            .alias(answer.instance_alias.as_str())
            .realtime_press(RealtimePress::Agent)
            .captures(resumed.captures)
            .waited_ms(resumed.waited_ms);
        match resumed.set_id.as_deref() {
            Some(set_id) => outcome.realtime_set(set_id),
            None => outcome,
        }
    };
    let error = match press {
        RealtimeAgentPress::NotSent => RuntimeHostError::request(
            RealtimeCode::NotPressed,
            OPERATION,
            RuntimeErrorCode::RecognitionFailed,
        )
        .with_outcome_values(|outcome| {
            values(outcome).realtime_evidence(RealtimeEvidence::InputRefused)
        }),
        RealtimeAgentPress::Sent | RealtimeAgentPress::Uncertain => RuntimeHostError::request(
            RealtimeCode::Unconfirmed,
            OPERATION,
            RuntimeErrorCode::RecognitionFailed,
        )
        .with_outcome_values(|outcome| {
            values(outcome).presses(u64::from(press == RealtimeAgentPress::Sent))
        }),
    };
    Some(error)
}

/// What one frame shows of a declaration's sets, by set index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// Paused pages of one set, with or without its battle pages, and no other page.
    Paused(usize),
    /// Battle pages of one set and no other page.
    Battle(usize),
    /// Pages of the package that are no set's, and no set's page.
    Elsewhere,
    /// Pages of two sets, or a set's page beside another page of the package.
    Ambiguous,
    /// No page of the package, or an evaluation that was not complete.
    Nothing,
}

/// What a frame whose evaluation was `complete` and matched `pages` (ids without the game prefix)
/// shows of `entry`'s sets. Within one set a paused page outweighs its battle pages (a pause menu
/// is drawn over its battle); the reader of the file refused a page that plays two parts.
fn seen(entry: &RealtimeServer, complete: bool, pages: &[String]) -> Seen {
    if !complete {
        return Seen::Nothing;
    }
    let mut sets = BTreeSet::new();
    let (mut paused, mut elsewhere) = (false, false);
    for page in pages {
        match entry
            .sets
            .iter()
            .position(|set| set.battle_pages.contains(page) || set.paused_pages.contains(page))
        {
            Some(index) => {
                sets.insert(index);
                paused |= entry.sets[index].paused_pages.contains(page);
            }
            None => elsewhere = true,
        }
    }
    let mut sets = sets.into_iter();
    match (sets.next(), sets.next(), elsewhere) {
        (None, _, false) => Seen::Nothing,
        (None, _, true) => Seen::Elsewhere,
        (Some(index), None, false) if paused => Seen::Paused(index),
        (Some(index), None, false) => Seen::Battle(index),
        _ => Seen::Ambiguous,
    }
}

/// One frame a judgement read and evaluated.
struct Round {
    frame: LabOperationFrame,
    complete: bool,
    /// The pages it matched, ids without the game prefix.
    pages: Vec<String>,
    /// The entry's clicks resolved on it, in their order.
    clicks: Vec<Option<Geometry>>,
    /// When its capture began and when its evaluation ended, on the Runtime's clock.
    begun: u64,
    ended: u64,
}

/// `set`'s `press` click as it resolves on `round`'s frame, a tap within an `i32`, with the
/// geometry it was resolved to; `None` where it does not resolve there.
fn resolved_click(
    round: &Round,
    set: usize,
    press: RealtimePress,
) -> Option<(InputAction, &Geometry)> {
    let geometry = round.clicks.get(click_index(set, press)?)?.as_ref()?;
    let Geometry::Tap { point, .. } = geometry else {
        return None;
    };
    let (Ok(x), Ok(y)) = (i32::try_from(point.x), i32::try_from(point.y)) else {
        return None;
    };
    Some((InputAction::Tap { x, y }, geometry))
}

/// What a judgement read and pressed so far.
struct JudgementLog {
    press: RealtimePress,
    started: u64,
    /// The last frames read, at most [`MAX_REALTIME_JUDGEMENT_FRAMES`] (S3 item 4).
    frames: Vec<RealtimeFrame>,
    /// Every frame read.
    captures: u64,
    set: Option<usize>,
    presses: u64,
    first_press: Option<u64>,
    last_press: Option<u64>,
    /// When the last frame read was judged.
    last_ended: u64,
}

impl JudgementLog {
    const fn new(press: RealtimePress, started: u64) -> Self {
        Self {
            press,
            started,
            frames: Vec::new(),
            captures: 0,
            set: None,
            presses: 0,
            first_press: None,
            last_press: None,
            last_ended: started,
        }
    }

    /// `round` read: counted, and listed among the last frames.
    fn read(&mut self, round: &Round) {
        if self.frames.len() == MAX_REALTIME_JUDGEMENT_FRAMES {
            self.frames.remove(0);
        }
        self.frames.push(RealtimeFrame {
            frame: round.frame.clone(),
            complete: round.complete,
            pages: round.pages.clone(),
            at_ms: round.begun.saturating_sub(self.started),
        });
        self.captures = self.captures.saturating_add(1);
        self.last_ended = round.ended;
    }

    /// A press whose input returned at `returned`.
    fn pressed(&mut self, returned: u64) {
        self.presses = self.presses.saturating_add(1);
        if self.first_press.is_none() {
            self.first_press = Some(returned);
        }
        self.last_press = Some(returned);
    }

    /// The judgement, ended at `ended` with `ending`, its set told from `entry`.
    fn finish(self, entry: &RealtimeServer, ending: Ending, ended: u64) -> Judged {
        let set = self.set.and_then(|index| entry.sets.get(index));
        Judged {
            judgement: RealtimeJudgement {
                press: self.press,
                verdict: ending.ok(),
                shortfall: ending.err(),
                set_id: set.map(|set| set.id.clone()),
                operable_while_paused: set.map(|set| set.operable_while_paused),
                presses: self.presses,
                waited_ms: ended.saturating_sub(self.started),
                captures: self.captures,
                frames: self.frames,
            },
            set: self.set,
            first_press: self.first_press,
            last_ended: self.last_ended,
        }
    }
}

/// How a judgement ended: its verdict or its shortfall.
type Ending = Result<RealtimeVerdict, RealtimeShortfall>;

/// One judgement with what a step reads of it.
struct Judged {
    judgement: RealtimeJudgement,
    set: Option<usize>,
    /// When its first press's input returned.
    first_press: Option<u64>,
    /// When the frame that ended it was judged.
    last_ended: u64,
}

/// What an action's judging answers: the judgement of the action, a step's resume and the time
/// the step let the battle run; since 0.12.195 a press's too, with what became of the agent's own
/// input.
struct Judgements {
    judgement: Option<RealtimeJudgement>,
    resumed: Option<RealtimeJudgement>,
    ran_ms: Option<u64>,
    agent_press: Option<RealtimeAgentPress>,
}

impl Judgements {
    fn one(judged: Judged) -> Self {
        Self {
            judgement: Some(judged.judgement),
            resumed: None,
            ran_ms: None,
            agent_press: None,
        }
    }

    /// The answer of the realtime takeover of `alias` that carries them, with `declaration` for a
    /// declaration.
    fn into_answer(
        self,
        alias: &str,
        declaration: Option<RealtimeDeclarationView>,
    ) -> RealtimeControlAnswer {
        RealtimeControlAnswer {
            instance_alias: alias.to_owned(),
            mode: RealtimeMode::Realtime,
            declaration,
            judgement: self.judgement.map(Box::new),
            resumed: self.resumed.map(Box::new),
            ran_ms: self.ran_ms,
            agent_press: self.agent_press,
            run_out: None,
        }
    }

    /// Those `answer` carries ([`Self::into_answer`]).
    fn of_answer(answer: RealtimeControlAnswer) -> Self {
        Self {
            judgement: answer.judgement.map(|judged| *judged),
            resumed: answer.resumed.map(|judged| *judged),
            ran_ms: answer.ran_ms,
            agent_press: answer.agent_press,
        }
    }

    /// Since 0.12.196: whether its one judgement, a hand-over's resume, saw the battle run.
    fn saw_battle_run(&self) -> bool {
        self.judgement
            .as_ref()
            .is_some_and(RealtimeJudgement::saw_battle_run)
    }

    /// Since 0.12.196: whether its one judgement, a hand-over's resume, found no battle on
    /// ([`RealtimeJudgement::found_no_battle`]).
    fn found_no_battle(&self) -> bool {
        self.judgement
            .as_ref()
            .is_some_and(RealtimeJudgement::found_no_battle)
    }

    /// Since 0.12.195: whether the agent's own input was sent or may have been.
    fn agent_input_left(&self) -> bool {
        matches!(
            self.agent_press,
            Some(RealtimeAgentPress::Sent | RealtimeAgentPress::Uncertain)
        )
    }

    /// Whether a judgement of it pressed, or the agent's own input was sent or may have been.
    fn pressed(&self) -> bool {
        self.agent_input_left()
            || [&self.judgement, &self.resumed]
                .into_iter()
                .flatten()
                .any(|judged| judged.presses > 0)
    }

    /// S3 item 1: the last judgement that pressed (a step's pause before its resume), ended
    /// unconfirmed by a failure that came after it, unless it fell short already. Since 0.12.195 the
    /// agent's own input is the last press where the pause after it pressed nothing: one that was
    /// sent then keeps no judgement of a pause, which is how its answer falls short, unless that
    /// judgement fell short itself.
    fn unconfirm_last_press(&mut self) {
        let paused_pressed = self
            .judgement
            .as_ref()
            .is_some_and(|judged| judged.presses > 0);
        if !paused_pressed && let (Some(press), Some(resumed)) = (self.agent_press, &self.resumed) {
            if press.fell_short(resumed, self.judgement.is_some()) {
                return;
            }
            if press == RealtimeAgentPress::Sent {
                if self
                    .judgement
                    .as_ref()
                    .is_some_and(|judged| !judged.fell_short())
                {
                    self.judgement = None;
                    self.ran_ms = None;
                }
                return;
            }
        }
        let last = [&mut self.judgement, &mut self.resumed]
            .into_iter()
            .flatten()
            .find(|judged| judged.presses > 0);
        if let Some(judged) = last
            && judged.shortfall.is_none()
        {
            judged.verdict = None;
            judged.shortfall = Some(RealtimeShortfall::Unconfirmed { limit: None });
        }
    }
}

/// What [`HostShared::judged_on_lease`] answers: the judgements, or the failure before any press, the
/// failure that came after a press (S3 item 1), and whether the judgement of a hand-over's resume saw
/// the battle run.
struct OnLease {
    judged: Result<Judgements, RequestFailure>,
    fault: Option<RequestFailure>,
    ran: bool,
}

/// What [`HostShared::judged_under_lease`] answers: the judgements, the instance and the lease,
/// and the failure that came after a press (S3 item 1); since 0.12.196 also whether the judgement of a
/// hand-over's resume saw the battle run, whatever came after it.
struct LeaseJudged {
    judgements: Judgements,
    instance_id: InstanceId,
    lease_id: LeaseId,
    fault: Option<RequestFailure>,
    ran: bool,
}

/// How one judgement goes: whether its press is confirmed by the page it leads to, whether it is a
/// step's pause after the step's own resume was pressed (S3 item 9: the set's paused page decides
/// nothing there until the entry's `settle_within_ms`), and, since 0.12.195, whether it is a
/// press's pause after its own resume was pressed and the battle not seen (another page decides
/// nothing there until then either: the battle may come after it).
#[derive(Debug, Clone, Copy)]
struct JudgeMode {
    confirm: bool,
    after_own_resume: bool,
    past_other_pages: bool,
}

impl JudgeMode {
    const CONFIRMED: Self = Self {
        confirm: true,
        after_own_resume: false,
        past_other_pages: false,
    };
}

/// Since 0.12.195: what became of the agent's own input of a press ([`Judging::agent_input`]): sent,
/// with when it returned on the Runtime's clock; refused before anything was sent; or failed at or
/// after its device.
enum AgentInput {
    Sent(u64),
    NotSent(RequestFailure),
    Uncertain(RequestFailure),
}

/// The reference of the committed frame `frame`, on which an input is sent.
fn input_frame_of(frame: &LabOperationFrame) -> Option<InputFrameReference> {
    frame
        .observation
        .artifact()
        .frame_id()
        .copied()
        .map(|frame_id| InputFrameReference {
            frame_id,
            width: frame.observation.width(),
            height: frame.observation.height(),
        })
}

/// One request's judging under its lease, by the declaration kept for the application.
struct Judging<'a> {
    host: &'a HostShared,
    action: &'a RealtimeAction,
    context: RealtimeRequest<'a>,
    alias: &'a str,
    /// The hold the request runs under, read again before each press (S3 item 9).
    hold: &'a Hold,
    token: &'a LeaseToken,
    instance_id: InstanceId,
    provenance: ExecutionBackendProvenance,
    declared: &'a mut RealtimeObserver,
    /// How long this request's first frame took to capture and judge, once read: a step begins its
    /// pause's first frame that much early.
    first_round_ms: Option<u64>,
    /// When the request's bound passes (S3 item 3), set when its judging starts.
    bound_at: u64,
    /// When the last frame's capture began: the next begins the package's sampling interval later
    /// and on a later millisecond (S3 item 4).
    last_round_begun: Option<u64>,
    /// S3 item 1: the failure that came after a press and ended its judgement unconfirmed.
    fault: Option<RequestFailure>,
}

impl Judging<'_> {
    fn run(&mut self) -> Result<Judgements, RequestFailure> {
        let action = self.action;
        self.bound_at = self
            .host
            .monotonic_ms()?
            .saturating_add(action.judging_bound_ms());
        match action {
            RealtimeAction::Step { run_ms } => self.step(*run_ms),
            RealtimeAction::Press { input, run_ms } => self.press_in_one(input, *run_ms),
            RealtimeAction::Resume | RealtimeAction::HandOver => Ok(Judgements::one(
                self.judge(RealtimePress::Resume, JudgeMode::CONFIRMED)?,
            )),
            RealtimeAction::Declare { .. } | RealtimeAction::AfterPress => Ok(Judgements::one(
                self.judge(RealtimePress::Pause, JudgeMode::CONFIRMED)?,
            )),
        }
    }

    /// A step of `run_ms`: its resume judged without confirmation; when it was pressed or the
    /// battle found running, the wait and the judgement of its pause. S3 item 1: a failure after
    /// its resume was pressed and before its pause's judgement pressed ends the resume unconfirmed.
    fn step(&mut self, run_ms: u64) -> Result<Judgements, RequestFailure> {
        let unconfirmed = JudgeMode {
            confirm: false,
            ..JudgeMode::CONFIRMED
        };
        let mut resumed = self.judge(RealtimePress::Resume, unconfirmed)?;
        let running_from = match (resumed.judgement.verdict, resumed.first_press, resumed.set) {
            (Some(RealtimeVerdict::Resumed), Some(pressed), Some(set)) => {
                pressed.saturating_add(self.declared.entry.sets[set].resume_lead_ms)
            }
            (Some(RealtimeVerdict::AlreadyRunning), _, _) => resumed.last_ended,
            // Not in battle, or not pressed: the step ends at its start.
            _ => {
                return Ok(Judgements {
                    judgement: None,
                    resumed: Some(resumed.judgement),
                    ran_ms: None,
                    agent_press: None,
                });
            }
        };
        let own_resume = resumed.first_press.is_some();
        // The coordinator's rulings of 12-20, item 5: the pause's first frame begins early by the
        // time this request's first frame took, so that its press lands at `run_ms`.
        let due = running_from
            .saturating_add(run_ms)
            .saturating_sub(self.first_round_ms.unwrap_or(0));
        let mode = JudgeMode {
            after_own_resume: own_resume,
            ..JudgeMode::CONFIRMED
        };
        let paused = match self.pause_after_wait(due, mode) {
            Ok(paused) => paused,
            Err(fault) if own_resume && !stops_runtime(&fault) => {
                self.fault = Some(fault);
                resumed.judgement.verdict = None;
                resumed.judgement.shortfall = Some(RealtimeShortfall::Unconfirmed { limit: None });
                return Ok(Judgements {
                    judgement: None,
                    resumed: Some(resumed.judgement),
                    ran_ms: None,
                    agent_press: None,
                });
            }
            Err(fault) => return Err(fault),
        };
        let ran_until = paused.first_press.unwrap_or(paused.last_ended);
        // A resume pressed and the set's paused page still the screen at the end of the pause's
        // looking: the resume did not take.
        if own_resume && paused.judgement.verdict == Some(RealtimeVerdict::AlreadyPaused) {
            resumed.judgement.verdict = None;
            resumed.judgement.shortfall = Some(RealtimeShortfall::Unconfirmed { limit: None });
        }
        Ok(Judgements {
            judgement: Some(paused.judgement),
            resumed: Some(resumed.judgement),
            ran_ms: Some(ran_until.saturating_sub(running_from)),
            agent_press: None,
        })
    }

    /// Since 0.12.195, a press in one action (see the module's description): the resume judged with
    /// its confirmation, the agent's own `input` sent once the battle was seen running and its
    /// countdown is over, and the pause judged, its press landing `run_ms` after the input returned.
    /// A failure after the resume's press or around the input is kept as the request's cause, the
    /// first one leading. Where the resume was pressed and the battle was not seen, the input is not
    /// sent and the pause is judged all the same: the battle may run.
    fn press_in_one(
        &mut self,
        input: &InputAction,
        run_ms: u64,
    ) -> Result<Judgements, RequestFailure> {
        // The resume ends at one judgement's bound of its own: the rest is the pause's.
        let whole = self.bound_at;
        self.bound_at = self
            .host
            .monotonic_ms()?
            .saturating_add(REALTIME_JUDGEMENT_BOUND_MS);
        let mut resumed = self.judge(RealtimePress::Resume, JudgeMode::CONFIRMED)?;
        self.bound_at = whole;
        let mut fault = self.fault.take();
        let running = resumed.judgement.saw_battle_run();
        if !running && resumed.first_press.is_none() {
            // Not in battle, or not pressed: nothing is running that this request resumed.
            return Ok(Judgements {
                judgement: None,
                resumed: Some(resumed.judgement),
                ran_ms: None,
                agent_press: Some(RealtimeAgentPress::NotSent),
            });
        }
        let running_from = self.running_from(&resumed);
        let mut agent_press = RealtimeAgentPress::NotSent;
        // The pause is judged at once, but for the time a press lets the battle run on.
        let mut pause_due = 0;
        if running {
            let shown = resumed
                .judgement
                .frames
                .last()
                .and_then(|shown| input_frame_of(&shown.frame));
            match self.agent_input(input, shown, running_from)? {
                AgentInput::Sent(returned) => {
                    agent_press = RealtimeAgentPress::Sent;
                    // As a step's pause: its first frame begins early by the time this request's
                    // first frame took, so that its press lands at `run_ms`.
                    pause_due = returned
                        .saturating_add(run_ms)
                        .saturating_sub(self.first_round_ms.unwrap_or(0));
                }
                AgentInput::NotSent(refusal) => fault = Some(refusal),
                AgentInput::Uncertain(failure) => {
                    // The lease ended with the device's failure: nothing more can be judged.
                    self.fault = Some(failure);
                    return Ok(Judgements {
                        judgement: None,
                        resumed: Some(resumed.judgement),
                        ran_ms: None,
                        agent_press: Some(RealtimeAgentPress::Uncertain),
                    });
                }
            }
        }
        let out_of_battle = resumed.judgement.pressed_out_of_battle();
        // The resume pressed and the battle not seen: neither the set's paused page nor another page
        // tells before the entry's time that the battle does not run, whichever of the two came first
        // (the pause menu may flash once more after a page between it and the battle).
        let mode = JudgeMode {
            after_own_resume: !running,
            past_other_pages: !running,
            ..JudgeMode::CONFIRMED
        };
        let (judgement, ran_ms, later) = match self.pause_after_wait(pause_due, mode) {
            Ok(paused) => {
                let ran_until = paused.first_press.unwrap_or(paused.last_ended);
                (
                    Some(paused.judgement),
                    Some(ran_until.saturating_sub(running_from)),
                    self.fault.take(),
                )
            }
            Err(later) if self.ends_request(&later) => {
                return Err(match agent_press {
                    RealtimeAgentPress::NotSent => later,
                    RealtimeAgentPress::Sent | RealtimeAgentPress::Uncertain => unanswered(later),
                });
            }
            Err(later) => {
                if out_of_battle {
                    // As a step's: a failure after the resume's press ends it unconfirmed.
                    resumed.judgement.verdict = None;
                    resumed.judgement.shortfall =
                        Some(RealtimeShortfall::Unconfirmed { limit: None });
                }
                (None, None, Some(later))
            }
        };
        self.fault = match (fault, later) {
            (Some(fault), Some(later)) => Some(followed_by(fault, &later)),
            (fault, later) => fault.or(later),
        };
        Ok(Judgements {
            judgement,
            resumed: Some(resumed.judgement),
            ran_ms,
            agent_press: Some(agent_press),
        })
    }

    /// Since 0.12.195: when the battle a press's resume judged runs: the set's `resume_lead_ms` after
    /// the application's last resume, this request's or, for a battle found running, an earlier
    /// one's, but then no sooner than the frame that found it running.
    fn running_from(&self, resumed: &Judged) -> u64 {
        let found_running = match resumed.first_press {
            Some(_) => 0,
            None => resumed.last_ended,
        };
        match (self.declared.last_press, resumed.set) {
            (Some((RealtimePress::Resume, at)), Some(set)) => at
                .saturating_add(self.declared.entry.sets[set].resume_lead_ms)
                .max(found_running),
            _ => resumed.last_ended,
        }
    }

    /// Since 0.12.195: the agent's own `input`, sent as it was given on the frame `shown`, which
    /// showed the battle running, once `running_from` is past, the lease and the hold were read
    /// again and every point of it lies on that frame (`invalid_input_coordinate` otherwise: the
    /// backends of most devices fail such a point as their device's fault, which ends the lease and
    /// would leave the battle running). Refused before it reached its device (that, a denial, or the
    /// lease or the hold gone) it was not sent; any other failure, however severe, leaves its sending
    /// unknown; one that poisons the Runtime is the request's.
    fn agent_input(
        &self,
        input: &InputAction,
        shown: Option<InputFrameReference>,
        running_from: u64,
    ) -> Result<AgentInput, RequestFailure> {
        match self.wait_until(running_from) {
            Ok(()) => {}
            Err(fault) if self.ends_request(&fault) => return Err(fault),
            Err(fault) => return Ok(AgentInput::NotSent(fault)),
        }
        if shown.is_some_and(|frame| !on_frame(input, &frame)) {
            return Ok(AgentInput::NotSent(denied(RuntimeHostError::request(
                RuntimeContractCode::InvalidInputCoordinate,
                OPERATION,
                RuntimeErrorCode::InvalidRequest,
            ))));
        }
        match self.send(input, shown) {
            Ok(returned) => Ok(AgentInput::Sent(returned)),
            Err(fault) if self.ends_request(&fault) => Err(unanswered(fault)),
            Err(fault) if fault.state == RuntimeReceiptState::Denied => {
                Ok(AgentInput::NotSent(fault))
            }
            Err(fault) => Ok(AgentInput::Uncertain(fault)),
        }
    }

    /// Whether `failure` ends this request as itself ([`ends_request`]).
    fn ends_request(&self, failure: &RequestFailure) -> bool {
        ends_request(self.action, failure)
    }

    /// The wait until `due`, with no lock held, then the request's lease and its hold read again (S3
    /// item 9).
    fn wait_until(&self, due: u64) -> Result<(), RequestFailure> {
        let now = self.host.monotonic_ms()?;
        if due > now {
            // No owner or instance lock is held while waiting on the request thread.
            self.host.kernel_pause(Duration::from_millis(due - now));
        }
        self.host.validate_lab_arrival_token(
            self.context.request,
            self.token,
            self.context.connection_id,
        )?;
        self.check_hold()
    }

    /// A step's wait until `due` ([`Self::wait_until`]) and the judgement of its pause in `mode`;
    /// since 0.12.195 a press's too.
    fn pause_after_wait(&mut self, due: u64, mode: JudgeMode) -> Result<Judged, RequestFailure> {
        self.wait_until(due)?;
        self.judge(RealtimePress::Pause, mode)
    }

    /// One judgement of `press` (see the module's description). S3 item 1: once it pressed, a
    /// failure that does not stop the Runtime ([`ends_request`]) ends it unconfirmed, the failure
    /// kept as the request's cause; before a press the failure is the judgement's.
    fn judge(&mut self, press: RealtimePress, mode: JudgeMode) -> Result<Judged, RequestFailure> {
        let started = self.host.monotonic_ms()?;
        let mut log = JudgementLog::new(press, started);
        let ending = match self.judging(&mut log, mode) {
            Ok(ending) => ending,
            Err(fault) if log.presses > 0 && !self.ends_request(&fault) => {
                self.fault = Some(fault);
                Err(RealtimeShortfall::Unconfirmed { limit: None })
            }
            Err(fault) => return Err(fault),
        };
        let ended = self.host.monotonic_ms()?;
        Ok(log.finish(&self.declared.entry, ending, ended))
    }

    /// The frames of one judgement of `log.press` and its presses, until its ending.
    fn judging(
        &mut self,
        log: &mut JudgementLog,
        mode: JudgeMode,
    ) -> Result<Ending, RequestFailure> {
        let press = log.press;
        let settle_until = log
            .started
            .saturating_add(self.declared.entry.settle_within_ms);
        let mut lacked = RealtimeEvidence::Unrecognized;
        // What the last frame shows where its page decides nothing before the time to look ends: S3
        // item 9, the set's paused page after a step's own resume; since 0.12.195 another page too
        // after a press's.
        let mut still = None;
        // Look: frame after frame, the first at once, until a page decides it.
        let set = loop {
            if log.captures > 0 {
                let now = self.host.monotonic_ms()?;
                let limit = if now >= self.bound_at {
                    Some(RealtimeLimit::Total)
                } else if now >= settle_until {
                    Some(RealtimeLimit::Settle)
                } else {
                    None
                };
                if let Some(limit) = limit {
                    if let Some(verdict) = still {
                        return Ok(Ok(verdict));
                    }
                    let evidence = lacked;
                    return Ok(Err(RealtimeShortfall::NotPressed {
                        evidence,
                        limit: Some(limit),
                    }));
                }
            }
            let round = self.round()?;
            log.read(&round);
            still = None;
            match (
                seen(&self.declared.entry, round.complete, &round.pages),
                press,
            ) {
                // No judgement is about the agent's own input: nothing would decide one.
                (Seen::Nothing, _) | (_, RealtimePress::Agent) => {
                    lacked = RealtimeEvidence::Unrecognized;
                }
                (Seen::Elsewhere, _) if mode.past_other_pages => {
                    still = Some(RealtimeVerdict::NotInBattle);
                    lacked = RealtimeEvidence::Unrecognized;
                }
                (Seen::Elsewhere, _) => return Ok(Ok(RealtimeVerdict::NotInBattle)),
                (Seen::Ambiguous, _) => {
                    return Ok(Err(RealtimeShortfall::NotPressed {
                        evidence: RealtimeEvidence::Ambiguous,
                        limit: None,
                    }));
                }
                (Seen::Paused(set), RealtimePress::Pause) => {
                    log.set = Some(set);
                    if !mode.after_own_resume {
                        return Ok(Ok(RealtimeVerdict::AlreadyPaused));
                    }
                    still = Some(RealtimeVerdict::AlreadyPaused);
                    lacked = RealtimeEvidence::Unrecognized;
                }
                (Seen::Battle(set), RealtimePress::Resume) => {
                    log.set = Some(set);
                    return Ok(Ok(RealtimeVerdict::AlreadyRunning));
                }
                (Seen::Battle(set), RealtimePress::Pause)
                | (Seen::Paused(set), RealtimePress::Resume) => {
                    log.set = Some(set);
                    let Some(click) = resolved_click(&round, set, press) else {
                        lacked = RealtimeEvidence::TargetMissing;
                        continue;
                    };
                    if self.repress_waits(&round, set, press) {
                        lacked = RealtimeEvidence::PressedRecently;
                        continue;
                    }
                    self.check_hold()?;
                    let returned = self.press(&round, set, press, click)?;
                    log.pressed(returned);
                    break set;
                }
            }
        };
        if !mode.confirm {
            return Ok(Ok(RealtimeVerdict::Resumed));
        }
        let (confirm_within, max_presses) = {
            let declared = &self.declared.entry.sets[set];
            (declared.confirm_within_ms, declared.max_presses)
        };
        // Confirm: frame after frame, at least one after every press, until the page the click
        // leads to.
        let mut just_pressed = true;
        loop {
            if !just_pressed {
                let now = self.host.monotonic_ms()?;
                let last_press = log.last_press.unwrap_or(log.started);
                if now >= self.bound_at {
                    return Ok(Err(RealtimeShortfall::Unconfirmed {
                        limit: Some(RealtimeLimit::Total),
                    }));
                }
                if now >= last_press.saturating_add(confirm_within) {
                    return Ok(Err(RealtimeShortfall::Unconfirmed {
                        limit: Some(RealtimeLimit::Confirm),
                    }));
                }
            }
            just_pressed = false;
            let round = self.round()?;
            log.read(&round);
            match (
                seen(&self.declared.entry, round.complete, &round.pages),
                press,
            ) {
                (Seen::Paused(shown), RealtimePress::Pause) if shown == set => {
                    return Ok(Ok(RealtimeVerdict::Paused));
                }
                (Seen::Battle(shown), RealtimePress::Resume) if shown == set => {
                    return Ok(Ok(RealtimeVerdict::Resumed));
                }
                (Seen::Elsewhere, _) => return Ok(Ok(RealtimeVerdict::NotInBattle)),
                // Still the page to press on: pressed again only where the click resolves, past
                // the set's `repress_after_ms` since the last press, within its `max_presses` and
                // before the request's bound.
                (Seen::Battle(shown), RealtimePress::Pause)
                | (Seen::Paused(shown), RealtimePress::Resume)
                    if shown == set && log.presses < max_presses =>
                {
                    let Some(click) = resolved_click(&round, set, press) else {
                        continue;
                    };
                    if self.repress_waits(&round, set, press)
                        || self.host.monotonic_ms()? >= self.bound_at
                    {
                        continue;
                    }
                    self.check_hold()?;
                    let returned = self.press(&round, set, press, click)?;
                    log.pressed(returned);
                    just_pressed = true;
                }
                _ => {}
            }
        }
    }

    /// S3 item 2: whether `round` began before `set`'s `repress_after_ms` passed since the
    /// application's last press of the same click, whichever request sent it.
    fn repress_waits(&self, round: &Round, set: usize, press: RealtimePress) -> bool {
        let repress_after = self.declared.entry.sets[set].repress_after_ms;
        matches!(
            self.declared.last_press,
            Some((pressed, at)) if pressed == press && round.begun < at.saturating_add(repress_after)
        )
    }

    /// S3 item 9: the application's pause read again: still the request's hold, or
    /// `realtime_hold_missing` with the pause found.
    fn check_hold(&self) -> Result<(), RequestFailure> {
        let held = self
            .host
            .require_realtime_hold(self.alias, &self.hold.reason)?;
        if held == *self.hold {
            Ok(())
        } else {
            let seen = Some((held.reason, Some(held.due_unix_ms)));
            Err(hold_missing(self.alias, &self.hold.reason, &seen))
        }
    }

    /// One frame under the request's lease: a capture transaction of the package's frame plan,
    /// fenced as a Lab operation's, and one evaluation of every page of the package with the
    /// entry's clicks resolved on it, recorded as a Lab operation's observation. S3 item 4: its
    /// capture begins the package's sampling interval after the last one began, and on a later
    /// millisecond, waiting with no lock held when it comes sooner.
    fn round(&mut self) -> Result<Round, RequestFailure> {
        if let Some(previous) = self.last_round_begun {
            let interval = self.declared.observer.frame_plan().interval_ms().max(1);
            let next = previous.saturating_add(interval);
            let now = self.host.monotonic_ms()?;
            if next > now {
                // No owner or instance lock is held while waiting on the request thread.
                self.host.kernel_pause(Duration::from_millis(next - now));
            }
        }
        let begun = self.host.monotonic_ms()?;
        self.last_round_begun = Some(begun);
        let LabObservationTransaction {
            samples,
            frame,
            fence,
        } = self.host.capture_lab_operation_transaction(
            self.context.request,
            self.token,
            self.context.connection_id,
            None,
            self.declared.observer.frame_plan(),
        )?;
        let read = LabOperationFrame {
            observation: frame.observation.clone(),
            verified: frame.verified,
            lease_valid_after_capture: fence.is_ok(),
        };
        fence?;
        let LabEvaluatedFrame {
            observation,
            matched_pages,
            clicks,
        } = self.host.evaluate_lab_frame_with_clicks(
            self.context.original,
            self.context.request,
            (&mut self.declared.observer, &self.declared.by_frame),
            (samples.as_slice(), &frame),
            self.instance_id,
            &self.declared.clicks,
        )?;
        let ended = self.host.monotonic_ms()?;
        if self.first_round_ms.is_none() {
            self.first_round_ms = Some(ended.saturating_sub(begun));
        }
        let game = self.declared.observer.game();
        Ok(Round {
            frame: read,
            complete: observation.status != PageObservationStatus::Partial,
            pages: matched_pages
                .iter()
                .map(|page| canonical_page_anchor(game, page))
                .collect(),
            clicks,
            begun,
            ended,
        })
    }

    /// Presses `set`'s `press` click, resolved on `round`'s frame as `click`, as a Lab operation
    /// presses an element of the projection: through the run's own exit under the display rule the
    /// frame was read under, bound to that frame, its checks and the lease's made by the
    /// input. Answers when its input returned, which the application's last press keeps (S3 item
    /// 2).
    fn press(
        &mut self,
        round: &Round,
        set: usize,
        press: RealtimePress,
        (action, geometry): (InputAction, &Geometry),
    ) -> Result<u64, RequestFailure> {
        let sent = {
            let observer = &self.declared.observer;
            // Workflow #522 S4c, S4d: a click that follows a target leaves in the anchor its
            // element would; a fixed box in none.
            let anchor = click_index(set, press)
                .and_then(|index| self.declared.clicks[index].target_id())
                .and_then(|target_id| {
                    observer.element_display_anchor(&serde_json::json!({ "target_id": target_id }))
                });
            // An element of the projection: `lab_selection_input` reads no more of the selection.
            let element = LabOperationSelection::Element { id: String::new() };
            lab_selection_input(
                observer.base(),
                observer.display_layout(),
                observer.safe_insets(),
                &round.frame,
                (&element, anchor),
                &action,
                Some(geometry),
            )?
        };
        let returned = self.send(&sent, input_frame_of(&round.frame))?;
        self.declared.last_press = Some((press, returned));
        Ok(returned)
    }

    /// Sends `action` under the request's lease on the frame `input_frame`; answers when its input
    /// returned.
    fn send(
        &self,
        action: &InputAction,
        input_frame: Option<InputFrameReference>,
    ) -> Result<u64, RequestFailure> {
        self.host.input(
            self.context.request,
            self.token,
            action,
            self.context.connection_id,
            self.provenance,
            RuntimeInputContext {
                run_links: None,
                source_step_action_id: None,
                before_frame_id: input_frame.map(|reference| reference.frame_id),
                input_frame,
                ..RuntimeInputContext::default()
            },
        )?;
        self.host.monotonic_ms().map_err(RequestFailure::from)
    }
}

/// Since 0.12.196, tests only: a write refused for want of room, which leaves the Runtime running.
#[cfg(test)]
fn refused_write_for_test() -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            SharedCode::CapacityAdmissionRefused,
            OPERATION,
            RuntimeErrorCode::InvalidRequest,
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// Workflow #513 B1-4 fix round 1, tests only.
#[cfg(test)]
impl RuntimeHost {
    /// The takeover of `alias` under the hold of `hold_reason` written realtime, or (`realtime`
    /// false) normal, as a declaration writes its row: no declaration is read, no package loaded
    /// and nothing judged.
    pub(crate) fn write_realtime_takeover_for_test(
        &self,
        alias: &str,
        hold_reason: &SchedulingPauseReason,
        realtime: bool,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(OPERATION)?;
        let hold = shared
            .require_realtime_hold(alias, hold_reason)
            .map_err(|failure| *failure.error)?;
        let row = realtime.then(|| HoldRow {
            instance_alias: alias.to_owned(),
            hold: hold.clone(),
            game: "fixture-game-a".to_owned(),
            server: "fixture-server-a".to_owned(),
            package_id: "fixture.realtime".to_owned(),
            since_unix_ms: 1,
        });
        shared
            .write_realtime_holds(alias, &hold, row)
            .map_err(|failure| *failure.error)
    }

    /// Since 0.12.195: the artifact store refuses the next terminal record of a `RealtimeControl`.
    pub(crate) fn refuse_realtime_record_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(OPERATION)?
            .realtime_record_refusal_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Since 0.12.196: the fact store refuses the next change of `host.realtime_holds`.
    pub(crate) fn refuse_realtime_row_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(OPERATION)?
            .realtime_row_refusal_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Since 0.12.195: what takes the pause of `alias` out of the pause table whenever it is called,
    /// as its hand-back does; a fake device's thread calls it while a request judges.
    pub(crate) fn pause_lift_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Box<dyn Fn() + Send + Sync>> {
        self.shared_ref(OPERATION)?;
        let owner = self.shared.as_ref().map(Arc::downgrade);
        let alias = alias.to_owned();
        Ok(Box::new(move || {
            let Some(shared) = owner.as_ref().and_then(std::sync::Weak::upgrade) else {
                return;
            };
            let lifted = lock(&shared.scheduling_pause, OPERATION)
                .and_then(|mut pauses| pauses.lift_instance(&alias));
            assert!(lifted.is_ok(), "the pause is lifted: {lifted:?}");
        }))
    }
}

// Since 0.12.196: what a receipt without an answer says of the agent's input.
#[cfg(test)]
mod tests;
