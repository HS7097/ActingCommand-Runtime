// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S2 (`runtime-client` 33; the owner's direction that a takeover is normal or realtime,
//! the agent declaring which; the coordinator's rulings of 12-20): `RealtimeControl`, by which
//! whoever holds an application under a takeover declares the takeover realtime or normal, and
//! asks what a realtime takeover does after a press, to resume and to step. Realtime S3 (since
//! 0.12.181; the owner's direction that a realtime takeover pauses the battle after every press)
//! makes a realtime takeover judge the screen and press its pause and resume clicks, under the
//! request's own lease.
//!
//! - **The hold.** Every action first reads the application's own pause: it must be of the
//!   request's `hold_reason`, byte for byte, and have a deadline (a tool's hold its request gave
//!   one; `contracts/scheduling-pause.md`, "Persistence and expiry"). Anything else is Denied
//!   `realtime_hold_missing` with the reason and the deadline found, before anything is read or
//!   written. The Runtime knows no reason's form; it compares the two as strings.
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
//!   `realtime_problem` saying which. S3: the package is then loaded for observation as a Lab
//!   operation loads one (the instance's template allowance and variants, the display layout rule
//!   its runs take), the targets of the entry's clicks among its explicit targets; one that does
//!   not load is `realtime_declaration_invalid` (`package_unreadable`). Then, under the pauses'
//!   persist gate, the hold is read again and the row written (with every row that no longer
//!   counts dropped), and (the coordinator's rulings of 12-20, item 2) the takeover is judged at
//!   once, as after a press: the declaration stands whatever the judgement found, which the answer
//!   tells.
//! - **Declare normal** drops the application's row, if it has one, the same way.
//! - **After a press** under a normal takeover is answered `normal` at once: no frame is captured,
//!   no lease taken, nothing recorded. `resume` and `step` under a normal takeover are Denied
//!   `realtime_not_declared`. Under a realtime takeover, after a press is the judgement of the
//!   pause, `resume` the judgement of the resume, and `step` both with a wait between them.
//!
//! **The judgement** (S3). Under a lease of its own the request reads frames one after another,
//! the first at once: each a capture transaction of the package's frame plan and one evaluation of
//! every page of the package, with the entry's clicks resolved on it, recorded as a Lab
//! operation's (`HostShared::capture_lab_operation_transaction`,
//! `HostShared::evaluate_lab_frame_with_clicks`). A frame shows the paused pages of one set
//! (with or without its battle pages), the battle pages of one set, other pages of the package
//! ("not in battle"), pages that tell no one reading apart (two sets, or a set's page beside
//! another), or nothing (no page, or an evaluation that was not complete). It presses only on a
//! frame that shows the set's page to press on and on which the click resolves; never on a frame
//! that shows nothing, is ambiguous or shows another page (the coordinator's rulings of 12-20,
//! items 1 and 7):
//!
//! | press  | paused page of S   | battle page of S    | another page    | ambiguous | nothing |
//! |--------|--------------------|---------------------|-----------------|-----------|---------|
//! | pause  | `already_paused`   | press S's pause     | `not_in_battle` | not press | look on |
//! | resume | press S's resume   | `already_running`   | `not_in_battle` | not press | look on |
//!
//! A click that does not resolve on the frame is not pressed (`target_missing`), and looking goes
//! on. Looking ends at the entry's `settle_within_ms` (not pressed: `unrecognized`, or
//! `target_missing` when the last frame showed the page without its target) or at the answer's
//! bound of frames. After a press the request looks for the page the click leads to (S's paused
//! page for a pause, S's battle page without a paused page for a resume) until the set's
//! `confirm_within_ms` after the last press (`unconfirmed`); another page of the package there is
//! `not_in_battle`; S's page to press on again is pressed again only on a frame whose capture began
//! at least `repress_after_ms` after the last press, on which the click resolves, while fewer than
//! the set's `max_presses` were sent. A step judges its resume without that confirmation, waits
//! with no lock held (as a Lab operation's sample waits) until the pause's first frame, begun
//! early by the time this request's first frame took to capture and judge, lands its press at
//! `run_ms` after the resume's input and the set's `resume_lead_ms` (or after the frame that found
//! the battle running), and judges the pause; a paused page of the set there, after a resume was
//! pressed, is the resume's `unconfirmed`. `not_pressed` and `unconfirmed` fail the request
//! (`realtime_not_pressed`, `realtime_unconfirmed`), its answer on the failed receipt; a
//! declaration's judgement never fails the declaration. The answer is also written as the
//! request's terminal record (`actingcommand.realtime-control.v1`). A handback or a deadline
//! resumes nothing: the game is left as it is (the coordinator's rulings of 12-20, the second of
//! the two items the owner has yet to settle).
//!
//! **The package in memory.** The loaded package is kept for the row it was loaded under, by
//! alias, and taken out for a request's time; a request of another row, a row written again, a
//! normal declaration and a missing hold drop it, and the next judgement loads it again from the
//! root (so after a restart). It is a cache, never state.
//!
//! Every time and count of a realtime battle is its declaration's; the Runtime keeps none of its
//! own (the answer's bound of frames is the shape's, [`MAX_REALTIME_JUDGEMENT_FRAMES`]). Every
//! failure ends this request alone: a capture, an evaluation or an input that fails fails it with
//! its own code, its lease let go; the Runtime and every other application go on (a record the
//! ledger cannot take stops the Runtime, as every record does, and a failure that fences the
//! instance leaves the lease to that fence, as a Lab operation's does).

use super::lab_operation::{LabEvaluatedFrame, LabObservationTransaction, lab_selection_input};
use super::online_observation::observation_integrity_failure;
use super::policy_dispatch::SchedulingPauseTable;
use super::standard_pack::GameRealtime;
use super::*;
use crate::codes::{HostCode, RealtimeCode};
use actingcommand_contract::codes::{ContractLocation, SanitizationCode};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::page_projection::Geometry;
use actingcommand_contract::{
    HolderId, InputFrameReference, LabOperationFrame, LabOperationSelection,
    MAX_REALTIME_JUDGEMENT_FRAMES, PageObservationStatus, REALTIME_CONTROL_RECORD_SCHEMA,
    REALTIME_HOLDS_FACT_KEY, RealtimeAction, RealtimeClick, RealtimeControlAnswer,
    RealtimeControlRecord, RealtimeDeclarationView, RealtimeEvidence, RealtimeFrame,
    RealtimeJudgement, RealtimeMode, RealtimePackage, RealtimePress, RealtimeProblem,
    RealtimeServer, RealtimeSetView, RealtimeShortfall, RealtimeVerdict, SchedulingPauseReason,
    StandardPackProblem, StandardPackRealtime, check_standard_pack_realtime_references,
    parse_standard_pack_realtime,
};
use actingcommand_execution_kernel::{PreparedPageObservation, canonical_page_anchor};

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

/// The request a `RealtimeControl` serves: the request itself and as validated, the holder its own
/// lease takes, and its connection.
#[derive(Clone, Copy)]
pub(super) struct RealtimeRequest<'a> {
    pub(super) original: &'a RuntimeRequest,
    pub(super) request: &'a ValidatedRuntimeRequest<'a>,
    pub(super) holder_id: HolderId,
    pub(super) connection_id: ConnectionId,
}

/// Realtime S3: what a realtime takeover of one application judges by, kept in memory by alias
/// (`HostShared::realtime_observers`): the row it was loaded for, the entry of the application's
/// server, its package loaded for observation, and the entry's clicks in the order the evaluation
/// resolves them (each set's pause, then its resume).
pub(super) struct RealtimeObserver {
    row: HoldRow,
    entry: RealtimeServer,
    observer: PreparedPageObservation,
    /// Workflow #522 S5: each frame takes the insets its own capture gives it.
    by_frame: bool,
    clicks: Vec<RealtimeClick>,
}

/// The place of `set`'s `press` click among the entry's clicks.
fn click_index(set: usize, press: RealtimePress) -> usize {
    match press {
        RealtimePress::Pause => set * 2,
        RealtimePress::Resume => set * 2 + 1,
    }
}

/// What a declaration was read as and held to: the place of `realtime.json`, the place of the
/// entry of the application's server in it, the entry and the directory of its package.
struct CheckedDeclaration {
    path: PathBuf,
    index: usize,
    entry: RealtimeServer,
    package_path: PathBuf,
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

/// `realtime_not_declared`: a `resume` or a `step` of `alias`, whose takeover under `hold` is
/// normal.
fn not_declared(alias: &str, hold: &Hold) -> RequestFailure {
    denied(
        RuntimeHostError::request(
            RealtimeCode::NotDeclared,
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
        action: RealtimeAction,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.require_physical_instance_alias(instance_alias)?;
        let hold = match self.require_realtime_hold(instance_alias, hold_reason) {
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
                    self.judged(context, instance_alias, declared, action, None)
                }
                None => Ok(completed(normal(instance_alias))),
            },
            RealtimeAction::Resume | RealtimeAction::Step { .. } => {
                match self.realtime_row(instance_alias, &hold)? {
                    Some(row) => {
                        let declared = self.realtime_observer(instance_alias, &row)?;
                        self.judged(context, instance_alias, declared, action, None)
                    }
                    None => Err(not_declared(instance_alias, &hold)),
                }
            }
        }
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

    /// Declares the takeover of `alias` under `hold` realtime: the declaration of its game and
    /// server read and held to its package, the package loaded, the row written, and the takeover
    /// judged at once (the coordinator's rulings of 12-20, item 2).
    fn declare_realtime(
        &self,
        context: RealtimeRequest<'_>,
        alias: &str,
        hold: &Hold,
        action: RealtimeAction,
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
        self.drop_realtime_observer(alias)?;
        let declared = self.load_realtime_observer(alias, &row, checked)?;
        self.write_realtime_holds(alias, hold, Some(row))?;
        self.judged(context, alias, declared, action, Some(declaration))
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
            .lab_display_layout(alias, observer.game())
            .map_err(denied)?;
        Ok(RealtimeObserver {
            row: row.clone(),
            observer: observer.with_display_layout(display.layout, display.safe_insets),
            by_frame: display.by_frame,
            entry,
            clicks,
        })
    }

    /// The package `alias`'s realtime takeover under `row` judges by: the one kept for that row,
    /// else the declaration read, held to its package and loaded again.
    fn realtime_observer(
        &self,
        alias: &str,
        row: &HoldRow,
    ) -> Result<RealtimeObserver, RequestFailure> {
        let kept = lock(&self.realtime_observers, OPERATION)?.remove(alias);
        if let Some(kept) = kept.filter(|kept| kept.row == *row) {
            return Ok(kept);
        }
        let checked = self.checked_declaration(alias, &row.game, &row.server)?;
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

    /// Realtime S3: the judgement `action` asks of `alias`'s realtime takeover, by `declared`,
    /// under a lease of the request's own: its answer (with `declaration` for a declaration),
    /// written as the request's terminal record once the lease was let go; a judgement that fell
    /// short fails the request with its code, the answer on the failed receipt. The package goes
    /// back to memory whatever the end.
    fn judged(
        &self,
        context: RealtimeRequest<'_>,
        alias: &str,
        mut declared: RealtimeObserver,
        action: RealtimeAction,
        declaration: Option<RealtimeDeclarationView>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let judged = self.judged_under_lease(context, alias, &mut declared, action);
        self.keep_realtime_observer(alias, declared)?;
        let (judgements, instance_id, lease_id) = judged?;
        let answer = RealtimeControlAnswer {
            instance_alias: alias.to_owned(),
            mode: RealtimeMode::Realtime,
            declaration,
            judgement: judgements.judgement.map(Box::new),
            resumed: judgements.resumed.map(Box::new),
            ran_ms: judgements.ran_ms,
        };
        let record = RealtimeControlRecord {
            schema_version: REALTIME_CONTROL_RECORD_SCHEMA.to_owned(),
            request_id: context.original.request_id(),
            instance_id,
            action,
            answer,
        };
        let bytes = serde_json::to_vec(&record)
            .map_err(|_| observation_integrity_failure(HostCode::LabTerminalEncodeFailed))?;
        let (_, verified) = self.persist_observation_artifact(
            &bytes,
            context.request.artifact_links(),
            context
                .request
                .event_links(Some(instance_id), Some(lease_id), None),
        )?;
        let answer = record.answer;
        let failure_outcome = shortfall_error(&answer).map(|error| error.receipt_outcome());
        Ok(OperationSuccess {
            state: if failure_outcome.is_some() {
                RuntimeReceiptState::Failed
            } else {
                RuntimeReceiptState::Completed
            },
            terminal: Some(terminal(&verified)),
            result: RuntimeResult::RealtimeControlled {
                answer: Box::new(answer),
            },
            failure_outcome,
        })
    }

    /// The lease, the judgements and the lease let go: a failure of the judgement is the request's
    /// with its own code, a failure to let the lease go after it its cleanup; with no failure the
    /// judgements, the instance and the lease.
    fn judged_under_lease(
        &self,
        context: RealtimeRequest<'_>,
        alias: &str,
        declared: &mut RealtimeObserver,
        action: RealtimeAction,
    ) -> Result<(Judgements, InstanceId, LeaseId), RequestFailure> {
        let resolved = self.resolve_instance(alias)?;
        let (instance_id, provenance) = (resolved.instance_id(), resolved.provenance());
        let lease = self.acquire_lease(RuntimeLeaseAcquisition {
            request: context.request,
            request_id: context.original.request_id(),
            instance_alias: alias,
            holder_id: context.holder_id,
            connection_id: context.connection_id,
            run_links: None,
            lease_ttl_ms: None,
            kind: ClaimKind::LabOperation,
        })?;
        let RuntimeResult::LeaseGranted { token } = lease.result else {
            return Err(observation_integrity_failure(
                HostCode::LabOperationLeaseResultInvalid,
            ));
        };
        let mut judging = Judging {
            host: self,
            context,
            token: &token,
            instance_id,
            provenance,
            declared,
            first_round_ms: None,
        };
        let judged = judging.run(action);
        let released = self.release_realtime_lease(context, &token, &judged);
        match (judged, released) {
            (Ok(judgements), Ok(())) => Ok((judgements, instance_id, token.lease_id())),
            (Ok(_), Err(cleanup)) => Err(cleanup),
            (Err(failure), Ok(())) => Err(failure),
            (Err(failure), Err(cleanup)) => Err(failure.with_cleanup_failure(*cleanup.error)),
        }
    }

    /// Lets the request's lease go, as a Lab operation's end does, unless the judgement failed in a
    /// way that stops the Runtime or fences the instance, which leaves the lease to that fence.
    fn release_realtime_lease(
        &self,
        context: RealtimeRequest<'_>,
        token: &LeaseToken,
        judged: &Result<Judgements, RequestFailure>,
    ) -> Result<(), RequestFailure> {
        if judged
            .as_ref()
            .is_err_and(|failure| failure.poison_runtime || failure.error.is_fatal())
        {
            return Ok(());
        }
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

/// The failure of an answer whose judgement fell short: `realtime_not_pressed` or
/// `realtime_unconfirmed` of that judgement (a step's resume before its pause); `None` for an
/// answer that did not fall short.
fn shortfall_error(answer: &RealtimeControlAnswer) -> Option<RuntimeHostError> {
    if !answer.fell_short() {
        return None;
    }
    let judged = [&answer.resumed, &answer.judgement]
        .into_iter()
        .flatten()
        .find(|judged| judged.fell_short())?;
    let alias = answer.instance_alias.as_str();
    let captures = judged.frames.len();
    let error = match judged.shortfall? {
        RealtimeShortfall::NotPressed { evidence } => RuntimeHostError::request(
            RealtimeCode::NotPressed,
            OPERATION,
            RuntimeErrorCode::RecognitionFailed,
        )
        .with_outcome_values(|outcome| {
            let outcome = outcome
                .alias(alias)
                .realtime_press(judged.press)
                .realtime_evidence(evidence)
                .captures(captures)
                .waited_ms(judged.waited_ms);
            match judged.set_id.as_deref() {
                Some(set_id) => outcome.realtime_set(set_id),
                None => outcome,
            }
        }),
        RealtimeShortfall::Unconfirmed => RuntimeHostError::request(
            RealtimeCode::Unconfirmed,
            OPERATION,
            RuntimeErrorCode::RecognitionFailed,
        )
        .with_outcome_values(|outcome| {
            let outcome = outcome
                .alias(alias)
                .realtime_press(judged.press)
                .presses(judged.presses)
                .captures(captures)
                .waited_ms(judged.waited_ms);
            match judged.set_id.as_deref() {
                Some(set_id) => outcome.realtime_set(set_id),
                None => outcome,
            }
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

/// What a judgement read and pressed so far.
struct JudgementLog {
    press: RealtimePress,
    started: u64,
    frames: Vec<RealtimeFrame>,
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
            set: None,
            presses: 0,
            first_press: None,
            last_press: None,
            last_ended: started,
        }
    }

    fn read(&mut self, round: &Round) {
        self.frames.push(RealtimeFrame {
            frame: round.frame.clone(),
            complete: round.complete,
            pages: round.pages.clone(),
            at_ms: round.begun.saturating_sub(self.started),
        });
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
    fn finish(
        self,
        entry: &RealtimeServer,
        ending: Result<RealtimeVerdict, RealtimeShortfall>,
        ended: u64,
    ) -> Judged {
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
                frames: self.frames,
            },
            set: self.set,
            first_press: self.first_press,
            last_ended: self.last_ended,
        }
    }
}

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
/// the step let the battle run.
struct Judgements {
    judgement: Option<RealtimeJudgement>,
    resumed: Option<RealtimeJudgement>,
    ran_ms: Option<u64>,
}

impl Judgements {
    fn one(judged: Judged) -> Self {
        Self {
            judgement: Some(judged.judgement),
            resumed: None,
            ran_ms: None,
        }
    }
}

/// One request's judging under its lease, by the declaration kept for the application.
struct Judging<'a> {
    host: &'a HostShared,
    context: RealtimeRequest<'a>,
    token: &'a LeaseToken,
    instance_id: InstanceId,
    provenance: ExecutionBackendProvenance,
    declared: &'a mut RealtimeObserver,
    /// How long this request's first frame took to capture and judge, once read: a step begins its
    /// pause's first frame that much early.
    first_round_ms: Option<u64>,
}

impl Judging<'_> {
    fn run(&mut self, action: RealtimeAction) -> Result<Judgements, RequestFailure> {
        match action {
            RealtimeAction::Step { run_ms } => self.step(run_ms),
            RealtimeAction::Resume => Ok(Judgements::one(self.judge(RealtimePress::Resume, true)?)),
            RealtimeAction::Declare { .. } | RealtimeAction::AfterPress => {
                Ok(Judgements::one(self.judge(RealtimePress::Pause, true)?))
            }
        }
    }

    /// A step of `run_ms`: its resume judged without confirmation; when it was pressed or the
    /// battle found running, the wait and the judgement of its pause.
    fn step(&mut self, run_ms: u64) -> Result<Judgements, RequestFailure> {
        let mut resumed = self.judge(RealtimePress::Resume, false)?;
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
                });
            }
        };
        // The coordinator's rulings of 12-20, item 5: the pause's first frame begins early by the
        // time this request's first frame took, so that its press lands at `run_ms`.
        let due = running_from
            .saturating_add(run_ms)
            .saturating_sub(self.first_round_ms.unwrap_or(0));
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
        let paused = self.judge(RealtimePress::Pause, true)?;
        let ran_until = paused.first_press.unwrap_or(paused.last_ended);
        // A resume pressed and the set's paused page still the screen: the resume did not take.
        if resumed.first_press.is_some()
            && paused.judgement.verdict == Some(RealtimeVerdict::AlreadyPaused)
        {
            resumed.judgement.verdict = None;
            resumed.judgement.shortfall = Some(RealtimeShortfall::Unconfirmed);
        }
        Ok(Judgements {
            judgement: Some(paused.judgement),
            resumed: Some(resumed.judgement),
            ran_ms: Some(ran_until.saturating_sub(running_from)),
        })
    }

    /// One judgement of `press` (see the module's description); with `confirm`, the press is
    /// confirmed by the page it leads to.
    fn judge(&mut self, press: RealtimePress, confirm: bool) -> Result<Judged, RequestFailure> {
        let started = self.host.monotonic_ms()?;
        let settle_until = started.saturating_add(self.declared.entry.settle_within_ms);
        let mut log = JudgementLog::new(press, started);
        let mut lacked = RealtimeEvidence::Unrecognized;
        // Look: frame after frame, the first at once, until a page decides it.
        let set = loop {
            if log.frames.len() >= MAX_REALTIME_JUDGEMENT_FRAMES
                || (!log.frames.is_empty() && self.host.monotonic_ms()? >= settle_until)
            {
                let evidence = lacked;
                return self.finish(log, Err(RealtimeShortfall::NotPressed { evidence }));
            }
            let round = self.round()?;
            log.read(&round);
            match (
                seen(&self.declared.entry, round.complete, &round.pages),
                press,
            ) {
                (Seen::Nothing, _) => lacked = RealtimeEvidence::Unrecognized,
                (Seen::Elsewhere, _) => {
                    return self.finish(log, Ok(RealtimeVerdict::NotInBattle));
                }
                (Seen::Ambiguous, _) => {
                    let evidence = RealtimeEvidence::Ambiguous;
                    return self.finish(log, Err(RealtimeShortfall::NotPressed { evidence }));
                }
                (Seen::Paused(set), RealtimePress::Pause) => {
                    log.set = Some(set);
                    return self.finish(log, Ok(RealtimeVerdict::AlreadyPaused));
                }
                (Seen::Battle(set), RealtimePress::Resume) => {
                    log.set = Some(set);
                    return self.finish(log, Ok(RealtimeVerdict::AlreadyRunning));
                }
                (Seen::Battle(set), RealtimePress::Pause)
                | (Seen::Paused(set), RealtimePress::Resume) => {
                    log.set = Some(set);
                    match self.press(&round, set, press)? {
                        Some(returned) => {
                            log.pressed(returned);
                            break set;
                        }
                        None => lacked = RealtimeEvidence::TargetMissing,
                    }
                }
            }
        };
        if !confirm {
            return self.finish(log, Ok(RealtimeVerdict::Resumed));
        }
        let (confirm_within, repress_after, max_presses) = {
            let declared = &self.declared.entry.sets[set];
            (
                declared.confirm_within_ms,
                declared.repress_after_ms,
                declared.max_presses,
            )
        };
        // Confirm: frame after frame, at least one, until the page the click leads to.
        let mut confirming = false;
        loop {
            let last_press = log.last_press.unwrap_or(started);
            if log.frames.len() >= MAX_REALTIME_JUDGEMENT_FRAMES
                || (confirming
                    && self.host.monotonic_ms()? >= last_press.saturating_add(confirm_within))
            {
                return self.finish(log, Err(RealtimeShortfall::Unconfirmed));
            }
            confirming = true;
            let round = self.round()?;
            log.read(&round);
            match (
                seen(&self.declared.entry, round.complete, &round.pages),
                press,
            ) {
                (Seen::Paused(shown), RealtimePress::Pause) if shown == set => {
                    return self.finish(log, Ok(RealtimeVerdict::Paused));
                }
                (Seen::Battle(shown), RealtimePress::Resume) if shown == set => {
                    return self.finish(log, Ok(RealtimeVerdict::Resumed));
                }
                (Seen::Elsewhere, _) => {
                    return self.finish(log, Ok(RealtimeVerdict::NotInBattle));
                }
                // Still the page to press on: pressed again only on a new frame past the set's
                // `repress_after_ms`, within its `max_presses`, where the click resolves.
                (Seen::Battle(shown), RealtimePress::Pause)
                | (Seen::Paused(shown), RealtimePress::Resume)
                    if shown == set
                        && round.begun.saturating_sub(last_press) >= repress_after
                        && log.presses < max_presses =>
                {
                    if let Some(returned) = self.press(&round, set, press)? {
                        log.pressed(returned);
                    }
                }
                _ => {}
            }
        }
    }

    /// The judgement `log` ended now with `ending`.
    fn finish(
        &self,
        log: JudgementLog,
        ending: Result<RealtimeVerdict, RealtimeShortfall>,
    ) -> Result<Judged, RequestFailure> {
        let ended = self.host.monotonic_ms()?;
        Ok(log.finish(&self.declared.entry, ending, ended))
    }

    /// One frame under the request's lease: a capture transaction of the package's frame plan,
    /// fenced as a Lab operation's, and one evaluation of every page of the package with the
    /// entry's clicks resolved on it, recorded as a Lab operation's observation.
    fn round(&mut self) -> Result<Round, RequestFailure> {
        let begun = self.host.monotonic_ms()?;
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
            (&mut self.declared.observer, self.declared.by_frame),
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

    /// Presses `set`'s `press` click on `round`'s frame when it resolves there, as a Lab operation
    /// presses an element of the projection: through the run's own exit under the display rule the
    /// frame was read under, bound to that frame, the foreground gate and the lease checked by the
    /// input. `None`, nothing sent, when the click does not resolve there; else when its input
    /// returned.
    fn press(
        &self,
        round: &Round,
        set: usize,
        press: RealtimePress,
    ) -> Result<Option<u64>, RequestFailure> {
        let index = click_index(set, press);
        let Some(Some(geometry)) = round.clicks.get(index) else {
            return Ok(None);
        };
        let Geometry::Tap { point, .. } = geometry else {
            return Ok(None);
        };
        let (Ok(x), Ok(y)) = (i32::try_from(point.x), i32::try_from(point.y)) else {
            return Ok(None);
        };
        let observer = &self.declared.observer;
        // Workflow #522 S4c, S4d: a click that follows a target leaves in the anchor its element
        // would; a fixed box in none.
        let anchor = self.declared.clicks[index]
            .target_id()
            .and_then(|target_id| {
                observer.element_display_anchor(&serde_json::json!({ "target_id": target_id }))
            });
        // An element of the projection: `lab_selection_input` reads no more of the selection.
        let element = LabOperationSelection::Element { id: String::new() };
        let sent = lab_selection_input(
            observer.base(),
            observer.display_layout(),
            observer.safe_insets(),
            &round.frame,
            (&element, anchor),
            &InputAction::Tap { x, y },
            Some(geometry),
        )?;
        let input_frame = round
            .frame
            .observation
            .artifact()
            .frame_id()
            .copied()
            .map(|frame_id| InputFrameReference {
                frame_id,
                width: round.frame.observation.width(),
                height: round.frame.observation.height(),
            });
        self.host.input(
            self.context.request,
            self.token,
            &sent,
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
        Ok(Some(self.host.monotonic_ms()?))
    }
}
