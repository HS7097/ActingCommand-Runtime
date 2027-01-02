// SPDX-License-Identifier: AGPL-3.0-only

//! The core operations of the CLI module (Workflow #434 LAB-2), and the debugging operations whose
//! source is no actinglab command (`run start`, `run stop`, `reset`, `drill` and, since #517
//! TAKEOVER, `takeover`, `handback`; since the console's live view's probe, `live-view probe`, and
//! since 0.12.205 `live-view control`).
//! Every core row is served by `crates/lab-ops`
//! (`served::SERVED`):
//! - the commands LAB-1 moved there with their own parsing (`dispatch`) are given actingctl's
//!   words for the operation's parameters and answer the line actingctl prints for them, on the
//!   Lab channel (`lab_ops::front`);
//! - every other one is called here with its parameters and shaped as actingctl's CLI shapes it:
//!   its result beside its success code, a refused receipt beside the receipt's outcome, a
//!   client failure as the client's outcome. An operation whose only source was an MCP tool
//!   answers `lab_operation_completed`.
//!
//! The instance is the operation's positional, an alias, an `instance_id` or an ADB port; one
//! status read resolves it where the request needs the alias.
//!
//! Workflow #434 LAB-5G1 (register §1.287, "Slice LAB-5G1"): moved here from actinglab's CLI
//! module (`apps/actinglab/src/cli_module/core_ops.rs`), so that another program serves these rows
//! with the same code. What stays the program's is given by its caller ([`Caller`]): where the
//! program acts ([`Place`]) and the developer text of a state root it could not locate. The three
//! helpers of actinglab's words this code reads moved with it ([`MORE_WORDS`], [`further_flags`],
//! [`parse_duration`]). The caller also says how the rows reach the Runtime
//! ([`Caller::connection`]): a connection made for each call as a front connects, as actinglab
//! does, or a connection it keeps.
//!
//! Workflow #434 LAB-5G1b (register §1.287, "Slice LAB-5G1b"): the caller also gives the answer
//! budget ([`Caller::budget`]; none: the whole answer, as the command line prints it) and the
//! binding of the cursors `events` and `diagnose`'s errors page issue and take
//! ([`Caller::cursor`]). An answer whose only source was an MCP tool answers
//! `lab_operation_completed`, a code of this crate's registry since that slice, whichever program
//! serves the row.
//!
//! Workflow #434 LAB-5B1 (register §1.287, "Slice LAB-5B1"): the code reads a row's parameters by
//! name only through the row's constant in [`crate::core_reads`] (`core_reads::Params`), and
//! builds the command line a row hands to a command of this crate from that row's constant there
//! ([`core_reads::Handed`]); the slice's tests hold each constant equal to the row.

// Workflow #434 LAB-5G1: as in actinglab, where this code was written (its `main.rs` allows it for
// the crate): a step that ends the call returns the call's line, `Exit`, as its error.
#![allow(clippy::result_large_err)]

use crate::budget::{self, Budget};
use crate::cli_line::{self, Exit};
use crate::codes::{ActingctlCode, ArgumentProblem};
use crate::core_reads::{self, Handed, Params, Part, Written};
use crate::events::CursorBinding;
use crate::front::{Connection, Reached};
use crate::instance_selector::{self, SelectorMiss};
use crate::table::Operation;
use crate::wait::{Waited, wait_at_most};
use crate::{
    binding_apply, capability_gap, code_lookup, configure, devices, diagnose, emulators, events,
    evidence_read, fact_publish, facts, frames, ladder_drill, ledger_hold, live_view_probe,
    material, material_export, observe_export, overview, packs, perf_preset, pools, reclaimed,
    remedy, report, routine_summary, run_evidence, run_list, run_show, schedule, scheduling,
    shutdown, standby, takeover, targets, task_lift, unresolved_readings, wait, wake_test,
};
use actingcommand_contract::codes::{ContractLocation, ReceiptCode};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    ContainedTaskPrerequisitePath, ContainedTaskRecoveryBinding, ContainedTaskRequest,
    LedgerHoldAction, LedgerHoldReason, LedgerHoldTarget, LiveViewEdge, MAX_LIVE_VIEW_FPS,
    MAX_LIVE_VIEW_MAX_EDGE, MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS, MIN_LIVE_VIEW_MAX_EDGE,
    MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS, OwnerEpoch, RealtimeMode, RequestId,
    RuntimeReceiptState, RuntimeResult, SchedulingPauseReason, TaskPauseLiftReason,
    ledger_hold_name_valid,
};
use actingcommand_runtime_client::{
    ContainedTaskResetOutcome, PreparedContainedTask, RuntimeClient, RuntimeClientConfig,
    RuntimeClientError, RuntimeFlowOutput,
};
use serde::Serialize;
use serde_json::{Map, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The member a result that is not a JSON object goes under (actingctl's `RESULT_MEMBER`).
const RESULT_MEMBER: &str = "result";
/// `pause`'s drain when none is given (the operation table's default; #463 S1-7: a recording's
/// hold waits the same, `scheduling::LAB_PAUSE_DRAIN_TIMEOUT_MS`).
const DEFAULT_DRAIN: Duration = Duration::from_millis(scheduling::LAB_PAUSE_DRAIN_TIMEOUT_MS);
/// Workflow #434 LAB-5B1: the rows whose steps other programs call with the parameters alone
/// ([`stop_target`], [`pack_schedule_rows`], [`run_start_prepared`], [`material_read`]), which read
/// them through that row's constant.
const TASK_STOP: &str = "task stop";
const PACK_SCHEDULE_SET: &str = "pack-schedule set";
const RUN_START: &str = "run start";
const MATERIAL: &str = "material";
/// #398 DB-1: the row that binds against a candidate configuration, and its parameter that names
/// one ([`candidate_words`]).
const DEVICES_BIND: &str = "devices bind";
const CANDIDATE: &str = "config";
/// #398 DB-2: the row that lists the devices, also against a candidate ([`candidate_words`]) and
/// where the place locates no state root ([`unlocated_words`]), and its parameter that names the
/// install root in place of the module's ([`handed_words`]); `standby packages` names a game root by
/// the same parameter.
const DEVICES: &str = "devices";
const ROOT_PARAM: &str = "root";
/// The developer text of an `expect` of `resume` that names no pause
/// (`scheduling::pause_expectation`): where one is read.
const EXPECT_TEXT: &str = "expect takes a pause as the Lab answered it, whole: status's \
     instances[].pause or global_pause, or the answer of pause; a JSON object with owner_epoch and \
     revision";

/// Workflow #434 LAB-5G1: where the program acts, as it finds it (actinglab's CLI module: from its
/// own place, `apps/actinglab/src/cli_module/place.rs`).
pub struct Place {
    /// The state root, or why it is unknown.
    pub state_root: Result<PathBuf, Outcome>,
    /// The install root, when the program runs from one.
    pub root: Option<PathBuf>,
}

/// Workflow #434 LAB-5G1: what the program that serves these rows gives them, which stays the
/// program's.
pub struct Caller<'a> {
    /// The program's place, asked for when a row needs it, as before: `packs` its install root
    /// first, then every row but `codes`, `gap`, `packs` and `standby packages` its state root.
    pub place: &'a dyn Fn() -> Place,
    /// The developer text of a state root the program could not locate.
    pub unlocated: &'a str,
    /// How the rows that reach the Runtime reach it: a connection made for the call as a front
    /// connects (actinglab: [`Connection::per_call`]), or one the caller keeps. Every such row
    /// takes it, each of the three ways: the words of a command of this crate (its `dispatch_on`),
    /// and the parameters read here. `codes`, `gap`, `packs` and `standby packages` read no Runtime.
    /// `devices` reads it only with `--with-runtime`. `devices bind` and `devices unbind` ask it to take the
    /// binding they wrote (`binding_apply`), and answer without one.
    pub connection: Connection<'a>,
    /// Workflow #434 LAB-5G1b: the answer budget. `None` (actinglab): the whole answer, the line
    /// the command line prints. `Some`: handed to the step that shapes the answer of `status`,
    /// `diagnose`, `events`, `schedule`, `runs`, `run evidence`, `codes` and (POOL-VIEW) `pools`
    /// (each cuts it; `pools` is never exported) and of
    /// `facts`, `config`, `packs`, `remedy`, `summary`, (since 0.12.197) `frames` and (since
    /// 0.12.206) the `ledger hold` rows but `export` (each writes
    /// it whole through the budget's export and answers its header, `answer_exported` the line's
    /// one warning, [`budget::line_members`]). Every other row answers whole whatever the budget.
    /// The coordinator's rulings of 12-20 on the kept session, item 8 (0.12.183): `frame` with
    /// `out` writes into `out` as a directory with a budget (MCP's export directory), else to
    /// `out` as a file, or into it when it is a folder that exists ([`frame_export`]).
    pub budget: Option<&'a Budget<'a>>,
    /// Workflow #434 LAB-5G1b: the binding of the cursors `events` issues and takes and of the
    /// cursor of `diagnose`'s errors page: a session and a connection generation (actinglab: a
    /// fresh one for each call, [`CursorBinding::fresh`]). The cursors of `runs` and `codes` bind
    /// to no session and do not take it.
    pub cursor: CursorBinding,
}

/// The operations of this module: the core rows (but those actinglab's own command serves) and
/// `run start`, `run stop`, `reset`, `drill`, `takeover`, `handback`, (Realtime S4) `takeover
/// mode` and (the console's live view, the Lab's probes) `live-view probe` and, since 0.12.205,
/// `live-view control`.
pub fn serves(operation: &Operation) -> bool {
    let name = operation.name.as_str();
    if matches!(
        name,
        "run start"
            | "run stop"
            | "reset"
            | "drill"
            | "takeover"
            | "handback"
            | "takeover mode"
            | live_view_probe::ROW
            | live_view_probe::control::ROW
    ) {
        return true;
    }
    // `app launch|restart|stop` are actinglab's own `session app` (the engine), and (Workflow #434
    // LAB-5F fix 1, a core row since the coordinator's ruling of 2026-11-11) `standard-pack check`
    // is actinglab's own `standard-pack check`; Workflow #464 P3: `standard-pack ready` likewise;
    // Workflow #463 V3: `package variables` likewise.
    operation.module == crate::table::OperationModule::Core
        && !matches!(
            name,
            "app launch"
                | "app restart"
                | "app stop"
                | "standard-pack check"
                | "standard-pack ready"
                | "package variables"
        )
}

/// Workflow #526 standby (since 0.12.193): whether `operation`, a row [`serves`] names, is served
/// only by a program that handed over its package reader (`standby::set_package_reader`): the row
/// `standby` and (since 0.12.200) `standby packages`, which list packages by the Runtime's own
/// judgement of them. The Lab's MCP server, which reads no packages, gives the row to a `serve` child
/// of actinglab, which does.
pub fn reads_packages(operation: &Operation) -> bool {
    matches!(
        operation.name.as_str(),
        standby::ROW | standby::PACKAGES_ROW
    )
}

/// The operation `operation` with `params`, as its line, for `caller`.
pub fn answer(operation: &Operation, params: &Map<String, Value>, caller: &Caller<'_>) -> Exit {
    let name = operation.name.as_str();
    // Offline operations: no state root; only `packs` reads the install root.
    let root = if name == "packs" {
        (caller.place)().root
    } else {
        None
    };
    if let Some(argv) = offline_words(operation, params, root.as_deref()) {
        return dispatched(match name {
            // Workflow #434 LAB-5G1b: within the caller's budget (`gap` has no shaping).
            "codes" => code_lookup::dispatch_within(&argv, caller.budget),
            "gap" => capability_gap::dispatch(&argv),
            _ => packs::dispatch_within(&argv, caller.budget),
        });
    }
    // Workflow #526 standby (since 0.12.200): `standby packages` reads the game root it names and
    // nothing else, before the place is asked for: an installer asks it before anything is installed.
    if name == standby::PACKAGES_ROW {
        return match standby_packages_line(operation, params) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    // #398 DB-1: `devices bind` against a candidate configuration binds into the state root the
    // candidate names, not the located one: its line needs none. Fix round 1: it is built before
    // the place is asked for, so that no configuration of the root decides it (`devices` takes the
    // install root's adb from a `--root` given, else from its program's place). #398 DB-2:
    // `devices` against a candidate the same way.
    if let Some(words) = candidate_words(operation, params) {
        return match words {
            Ok(argv) => dispatched(devices::dispatch(&argv)),
            Err(exit) => exit,
        };
    }
    let located = (caller.place)();
    let state_root = match &located.state_root {
        Ok(state_root) => state_root.clone(),
        // #398 DB-2: `devices` lists where no state root is located, and says it read no binding;
        // fix round 1: with the place's refusal as the cause.
        Err(outcome) => {
            return match unlocated_words(operation, params) {
                Some(Ok(argv)) => dispatched(devices::dispatch_unlocated(&argv, outcome)),
                Some(Err(exit)) => exit,
                None => cli_line::failure(outcome, Some(caller.unlocated)),
            };
        }
    };
    if let Some(exit) = dispatched_with_state_root(operation, params, &located, &state_root, caller)
    {
        return exit;
    }
    // The operations called here take only the row's parameters: a flag or word the row does not
    // declare is refused by name, never ignored (Workflow #434 LAB-5A: the words refuse it first,
    // since no core row has `params_more`).
    if let Some((further, _)) = further_flags(operation, params).first() {
        return usage(&flag_name(further), ArgumentProblem::Unknown);
    }
    // Workflow #434 LAB-5B1: from here every parameter is read by name through the row's constant
    // (`words`, which no row declares, is one of `core_reads::EXCEPTIONS`).
    let params = Params::of(&operation.name, params);
    if let Some(word) = list_of(params, MORE_WORDS).and_then(|words| words.first().cloned()) {
        return usage(&word, ArgumentProblem::Unknown);
    }
    // Workflow #467 RPT-1: the report refuses its output before it connects.
    if name == report::ROW {
        return match report_line(params, &located, &state_root, caller.connection) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    // #517 TAKEOVER: `takeover` refuses its minutes, and `handback` its takeover id, before it
    // connects; both rows read the members of the device as the Runtime of the install root allows
    // its facts to be read. Realtime S4: and `takeover mode`, which refuses its takeover id and its
    // mode before it connects, as `takeover` refuses its mode.
    if name == takeover::TAKEOVER || name == takeover::HANDBACK || name == takeover::TAKEOVER_MODE {
        return match takeover_line(name, params, &located, &state_root, caller.connection) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    // A pause lifted by hand (0.12.183): `task lift` refuses its word before it connects, and is
    // asked only of a Runtime that serves it.
    if name == task_lift::ROW {
        return match task_lift_line(params, &located, &state_root, caller.connection) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    // Workflow #285 (since 0.12.206): the `ledger hold` rows refuse what their words or their file say
    // wrong before they connect, and are asked only of a Runtime that serves them.
    if ledger_hold::serves(name) {
        return match ledger_hold_line(name, params, &located, &state_root, caller) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    // The console's live view, the Lab's probe: `live-view probe` refuses its seconds, its rate and
    // its edge before it connects (the coordinator's rulings of 12-20 on the probe, item 11).
    if name == live_view_probe::ROW {
        return match live_view_probe_line(params, &located, &state_root, caller.connection) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    // Since 0.12.205 (the Lab's probe of a device window's control): `live-view control` refuses its
    // point and its wait before it connects.
    if name == live_view_probe::control::ROW {
        return match live_view_control_line(params, &located, &state_root, caller.connection) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    // Workflow #526 standby: `standby` reads the packages of the install root beside the Runtime.
    if name == standby::ROW {
        return match standby_line(params, &located, &state_root, caller.connection) {
            Ok(exit) | Err(exit) => exit,
        };
    }
    let client = match connect(&state_root, caller.connection) {
        Ok(client) => client,
        Err(exit) => return exit,
    };
    let answered = if name == "shutdown" {
        shutdown_line(params, client, &state_root)
    } else {
        served(name, params, &client, caller.budget)
    };
    match answered {
        Ok(exit) | Err(exit) => exit,
    }
}

/// `shutdown [--wait]`: the receipt and, with a wait, the shutdown seen to complete. The client
/// is given to the wait, which closes its connection first (Workflow #434 LAB-5G1: a connection
/// made for this call; a kept one is the caller's, and the wait drops only a clone of it, so the
/// caller's connection stays open while the wait reads the shutdown).
fn shutdown_line(params: Params<'_>, client: Reached<'_>, state_root: &Path) -> Result<Exit, Exit> {
    let receipt = shutdown::request(&client).map_err(|error| client_failed(&error))?;
    let mut members = Map::new();
    members.insert(
        "receipt".to_owned(),
        serde_json::to_value(&receipt).map_err(|error| output_failed(&error))?,
    );
    let Some(wait) = duration(params, "wait")? else {
        return Ok(cli_line::success(
            members,
            &Outcome::new(ActingctlCode::RuntimeShutdownRequested),
        ));
    };
    let shutdown = shutdown::wait(client.into_client(), state_root, wait).map_err(|outcome| {
        cli_line::refused(
            &outcome,
            Some("the accepted shutdown was not seen to complete"),
        )
    })?;
    members.insert("shutdown".to_owned(), shutdown);
    Ok(cli_line::success(
        members,
        &Outcome::new(ActingctlCode::RuntimeShutdownCompleted),
    ))
}

/// Workflow #467 RPT-1 (`contracts/problem-report.md`): `report export [<inst>] --out <dir>
/// [--view errors] [--since <d>] [--until-unix-ms <ms>] [--max-runs <n>] [--max-mib <n>]
/// [--no-frames]`, and (Workflow #467 RPT-2) `report export --view run --id <id> --out <dir>
/// [--max-mib <n>] [--no-frames]` ([`report_run`]; the view `errors` refuses an `--id`,
/// `conflicting`). Its parameters are read and its output is refused inside the installation
/// root or the state root before anything is read or the Runtime is reached; then the report is
/// read on `connection` and written. A Runtime that does not answer is the client's failure:
/// the part that needs no Runtime comes with a later slice.
fn report_line(
    params: Params<'_>,
    place: &Place,
    state_root: &Path,
    connection: Connection<'_>,
) -> Result<Exit, Exit> {
    let run = match text(params, "view") {
        None | Some(report::VIEW_ERRORS) if params.contains_key("id") => {
            return Err(usage("--id", ArgumentProblem::Conflicting));
        }
        None | Some(report::VIEW_ERRORS) => None,
        Some(report::VIEW_RUN) => Some(report_run(params)?),
        Some(_) => return Err(usage("--view", ArgumentProblem::NotRecognised)),
    };
    let out = text(params, "out").ok_or_else(|| usage("--out", ArgumentProblem::Required))?;
    let out = std::path::absolute(out).map_err(|_| usage("--out", ArgumentProblem::Unusable))?;
    // The view `run` refused it already: only the view `errors` uses it.
    let max_runs = within(
        params,
        "max_runs",
        (1, report::MAX_RUNS),
        report::DEFAULT_RUNS,
    )?;
    let max_mib = within(
        params,
        "max_mib",
        (report::MIN_MIB, report::MAX_MIB),
        report::DEFAULT_MIB,
    )?;
    let now_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(millis)
        .map_err(|_| cli_line::refused(&Outcome::new(ActingctlCode::ClockUnavailable), None))?;
    let view = match run {
        Some(id) => report::View::Run(id),
        None => report::View::Errors(report::ErrorsAsked {
            instance: text(params, "instance").map(str::to_owned),
            window: report_window(params, now_unix_ms)?,
            max_runs: usize::try_from(max_runs).unwrap_or(usize::MAX),
        }),
    };
    let request = report::Request {
        view,
        out,
        now_unix_ms,
        max_bytes: max_mib.saturating_mul(report::MIB),
        frames: !switch(params, "no_frames"),
    };
    report::refuse_output(&request.out, place.root.as_deref(), state_root)
        .map_err(|outcome| cli_line::refused(&outcome, None))?;
    let client = connect(state_root, connection)?;
    let source = report::RuntimeSource::new(&client, Instant::now() + report::READ_BUDGET);
    let installed = report::installed(place.root.as_deref());
    let exported = report::export(
        &source,
        &request,
        &installed,
        &report::Mask::of_this_process(),
    )
    .map_err(|outcome| cli_line::refused(&outcome, None))?;
    Ok(report::line(&exported))
}

/// Workflow #467 RPT-2: the id the view `run` exports, a request_id or a run_id as `run show` takes
/// it: absent it is `required`, text that is neither `not_recognised`. The parameters that choose
/// the runs of the view `errors` say nothing of a run named by its id, and each one given is
/// refused `conflicting`, never ignored.
fn report_run(params: Params<'_>) -> Result<String, Exit> {
    if let Some(chooses) = ["instance", "since", "until_unix_ms", "max_runs"]
        .into_iter()
        .find(|name| params.contains_key(name))
    {
        return Err(usage(&flag_name(chooses), ArgumentProblem::Conflicting));
    }
    let id = text(params, "id").ok_or_else(|| usage("--id", ArgumentProblem::Required))?;
    if run_show::by_request_id(id).is_none() && run_show::by_run_id(id).is_none() {
        return Err(usage("--id", ArgumentProblem::NotRecognised));
    }
    Ok(id.to_owned())
}

/// The window of the report's view `errors`: `since` back from `now_unix_ms` (a day, at most
/// [`report::MAX_WINDOW`]) to `until_unix_ms`, which lies in it.
fn report_window(params: Params<'_>, now_unix_ms: u64) -> Result<report::Window, Exit> {
    let since = duration(params, "since")?.unwrap_or(report::DEFAULT_WINDOW);
    if since > report::MAX_WINDOW {
        let oldest_unix_ms = now_unix_ms.saturating_sub(millis(report::MAX_WINDOW));
        return Err(cli_line::failure(
            &Outcome::new(ActingctlCode::SinceOutOfRange).range_min(oldest_unix_ms),
            None,
        ));
    }
    let since_unix_ms = now_unix_ms.saturating_sub(millis(since));
    let until_unix_ms = unsigned(params, "until_unix_ms")?;
    if until_unix_ms.is_some_and(|until| until < since_unix_ms) {
        return Err(usage("--until-unix-ms", ArgumentProblem::Conflicting));
    }
    Ok(report::Window {
        since_unix_ms,
        until_unix_ms,
    })
}

/// #517 TAKEOVER (`contracts/lab-two-entries.md` §9.3, "Taking an application over"):
/// `takeover <inst> [--minutes <n>] [--mode <mode>]`, `handback <inst> --takeover <id>` and
/// (Realtime S4) `takeover mode <inst> --takeover <id> --mode <mode>` (`name`). `minutes`
/// (takeover only) is refused out of [`takeover::MIN_MINUTES`] to [`takeover::MAX_MINUTES`], or no
/// whole number, and (fix round 1) the takeover id (handback and takeover mode) when it is absent
/// (`required`) or no takeover id (`not_recognised`, [`takeover::TakeoverId::parse`]), and
/// (Realtime S4) the mode when it is no text (`wrong_type`), neither `normal` nor `realtime`
/// (`not_recognised`) or, for takeover mode, absent (`required`; takeover's is `normal` then),
/// before the Runtime is reached. A realtime takeover and every takeover mode are then refused,
/// before the Runtime is reached, unless the install root's Runtime judges realtime
/// ([`takeover::realtime_served`]). Then the row's steps on one connection (`takeover::take`,
/// `takeover::hand_back`, `takeover::switch`). Its answer beside `lab_operation_completed`; a
/// refusal with what the call did beside its outcome.
fn takeover_line(
    name: &str,
    params: Params<'_>,
    place: &Place,
    state_root: &Path,
    connection: Connection<'_>,
) -> Result<Exit, Exit> {
    // The row's own parameter, read before the Runtime is reached.
    enum Given {
        Take {
            minutes: u64,
            mode: RealtimeMode,
        },
        HandBack {
            id: takeover::TakeoverId,
        },
        Switch {
            id: takeover::TakeoverId,
            mode: RealtimeMode,
        },
    }
    let given = if name == takeover::HANDBACK {
        Given::HandBack {
            id: takeover_id(params)?,
        }
    } else if name == takeover::TAKEOVER_MODE {
        let id = takeover_id(params)?;
        let mode =
            takeover_mode(params)?.ok_or_else(|| usage("--mode", ArgumentProblem::Required))?;
        Given::Switch { id, mode }
    } else {
        let minutes = within(
            params,
            "minutes",
            (takeover::MIN_MINUTES, takeover::MAX_MINUTES),
            takeover::DEFAULT_MINUTES,
        )?;
        let mode = takeover_mode(params)?.unwrap_or(RealtimeMode::Normal);
        Given::Take { minutes, mode }
    };
    let selector = required_text(params, "instance")?;
    let root = place.root.as_deref();
    // Realtime S4: realtime is asked only of a Runtime that judges it; nothing is held or sent
    // otherwise.
    if matches!(
        given,
        Given::Take {
            mode: RealtimeMode::Realtime,
            ..
        } | Given::Switch { .. }
    ) {
        takeover::realtime_served(root).map_err(takeover::Refusal::into_exit)?;
    }
    let client = connect(state_root, connection)?;
    let answered = match &given {
        Given::Take { minutes, mode } => takeover::take(&client, selector, *minutes, *mode, root),
        Given::HandBack { id } => takeover::hand_back(
            &client,
            selector,
            id,
            root,
            &|| connect_again(state_root, connection),
            &live_view_probe::MonotonicClock::default(),
        ),
        Given::Switch { id, mode } => takeover::switch(&client, selector, id, *mode),
    };
    Ok(match answered {
        Ok(answer) => {
            cli_line::success(answer, &Outcome::new(ActingctlCode::LabOperationCompleted))
        }
        Err(refusal) => refusal.into_exit(),
    })
}

/// A pause lifted by hand (0.12.183; `runtime-client` 36; [`task_lift`]): `task lift <inst>
/// <task> [--decision <id>] [--reason <word>]`, `LiftTaskPause`. The word (`checked` when absent)
/// is refused when it is no text (`wrong_type`) or not one of its closed list (`not_recognised`),
/// and the row is refused unless the install root's Runtime serves it
/// ([`task_lift::lift_served`]), both before the Runtime is reached. Then one status read resolves
/// the instance and the request is sent. The answer is the pause lifted beside the request's
/// success code; a refusal is the refused receipt beside its outcome.
fn task_lift_line(
    params: Params<'_>,
    place: &Place,
    state_root: &Path,
    connection: Connection<'_>,
) -> Result<Exit, Exit> {
    let reason = match params.get("reason") {
        None => TaskPauseLiftReason::DEFAULT,
        Some(Value::String(word)) => TaskPauseLiftReason::named(word)
            .ok_or_else(|| usage("--reason", ArgumentProblem::NotRecognised))?,
        Some(_) => return Err(usage("--reason", ArgumentProblem::WrongType)),
    };
    let selector = required_text(params, "instance")?;
    let task = required_text(params, "task")?;
    let decision = text(params, "decision");
    task_lift::lift_served(place.root.as_deref())
        .map_err(|outcome| cli_line::refused(&outcome, Some(task_lift::UNSERVED_TEXT)))?;
    let client = connect(state_root, connection)?;
    let alias = alias_of(&client, selector)?;
    let lifted = match client.lift_task_pause(&alias, task, decision, reason) {
        Ok(lifted) => lifted,
        Err(error) => return receipt_refused(error),
    };
    let members = serde_json::to_value(lifted)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        members,
        &Outcome::new(ReceiptCode::LiftTaskPauseCompleted),
    ))
}

/// Workflow #285 (since 0.12.206; `runtime-client` 56; [`ledger_hold`]): the `ledger hold` rows. The
/// row's words, an import's file and the install root's Runtime ([`ledger_hold::served`]) are judged
/// before the Runtime is reached; a new range of one application then takes one status read, which
/// resolves it. The answer is the holds changed, or every hold, beside the request's success code, an
/// export the file it wrote; a refused change is its receipt beside its outcome.
fn ledger_hold_line(
    row: &str,
    params: Params<'_>,
    place: &Place,
    state_root: &Path,
    caller: &Caller<'_>,
) -> Result<Exit, Exit> {
    let out = match row {
        ledger_hold::EXPORT => Some(ledger_hold_out(params)?),
        _ => None,
    };
    let change = match row {
        ledger_hold::ADD => Some(ledger_hold_added(params)?),
        ledger_hold::RELEASE => Some(LedgerHoldAction::Release {
            name: ledger_hold_name(params)?,
        }),
        ledger_hold::IMPORT => {
            let holds = ledger_hold::read_file(Path::new(required_text(params, "file")?))
                .map_err(|outcome| cli_line::refused(&outcome, Some(ledger_hold::FILE_TEXT)))?;
            Some(LedgerHoldAction::Import { holds })
        }
        _ => None,
    };
    ledger_hold::served(place.root.as_deref())
        .map_err(|outcome| cli_line::refused(&outcome, Some(ledger_hold::UNSERVED_TEXT)))?;
    let client = connect(state_root, caller.connection)?;
    let changes = change.is_some();
    let (answer, code) = match change {
        Some(mut action) => {
            if let LedgerHoldAction::Add {
                target: LedgerHoldTarget::Range { instance_alias, .. },
                ..
            } = &mut action
            {
                *instance_alias = optional_alias(&client, params)?;
            }
            match client.ledger_hold(action) {
                Ok(change) => (
                    serde_json::to_value(change),
                    ReceiptCode::LedgerHoldCompleted,
                ),
                Err(error) => return receipt_refused(error),
            }
        }
        None => {
            let view = client
                .ledger_holds()
                .map_err(|error| client_failed(&error))?;
            if let Some(out) = out {
                let written = ledger_hold::write_out(&out, view)
                    .map_err(|outcome| cli_line::refused(&outcome, None))?;
                return Ok(completed(Value::Object(written)));
            }
            (
                serde_json::to_value(view),
                ReceiptCode::LedgerHoldViewCompleted,
            )
        }
    };
    let answer = answer.map_err(|error| output_failed(&error))?;
    let members = ledger_hold::line_members(answer, changes, caller.budget)
        .map_err(|outcome| cli_line::refused(&outcome, None))?;
    Ok(cli_line::success(members, &Outcome::new(code)))
}

/// The name of a ledger hold: absent `required`, one no hold can have `unusable`.
fn ledger_hold_name(params: Params<'_>) -> Result<String, Exit> {
    let name = required_text(params, "name")?;
    if ledger_hold_name_valid(name) {
        Ok(name.to_owned())
    } else {
        Err(usage("<name>", ArgumentProblem::Unusable))
    }
}

/// The file an export is written to, absolute; a folder that exists is `unusable`.
fn ledger_hold_out(params: Params<'_>) -> Result<PathBuf, Exit> {
    let out = text(params, "out").ok_or_else(|| usage("--out", ArgumentProblem::Required))?;
    let out = std::path::absolute(out).map_err(|_| usage("--out", ArgumentProblem::Unusable))?;
    if out.is_dir() {
        return Err(usage("--out", ArgumentProblem::Unusable));
    }
    Ok(out)
}

/// The new hold `ledger hold add` asks for: of a run, or of a time, with which `--run` is
/// `conflicting`; its reason is required. A range's application is filled in once the Runtime is
/// reached.
fn ledger_hold_added(params: Params<'_>) -> Result<LedgerHoldAction, Exit> {
    let name = ledger_hold_name(params)?;
    let reason =
        text(params, "reason").ok_or_else(|| usage("--reason", ArgumentProblem::Required))?;
    let reason =
        LedgerHoldReason::new(reason).map_err(|_| usage("--reason", ArgumentProblem::Unusable))?;
    let (from, to) = (
        unsigned(params, "from_unix_ms")?,
        unsigned(params, "to_unix_ms")?,
    );
    let target = match text(params, "run") {
        Some(run) => {
            if let Some(other) = ["instance", "from_unix_ms", "to_unix_ms"]
                .into_iter()
                .find(|name| params.contains_key(name))
            {
                return Err(usage(&flag_name(other), ArgumentProblem::Conflicting));
            }
            let run_id = run_evidence::parse_run_id(run)
                .ok_or_else(|| usage("--run", ArgumentProblem::NotRecognised))?;
            LedgerHoldTarget::Run { run_id }
        }
        None => {
            let required = |name: &str| usage(&flag_name(name), ArgumentProblem::Required);
            let from_unix_ms = from.ok_or_else(|| required("from_unix_ms"))?;
            let to_unix_ms = to.ok_or_else(|| required("to_unix_ms"))?;
            if to_unix_ms < from_unix_ms {
                return Err(usage("--to-unix-ms", ArgumentProblem::Conflicting));
            }
            LedgerHoldTarget::Range {
                instance_alias: None,
                from_unix_ms,
                to_unix_ms,
            }
        }
    };
    Ok(LedgerHoldAction::Add {
        name,
        target,
        reason,
    })
}

/// Workflow #526 standby (since 0.12.193; [`standby`]): `standby [<inst>] [--all]`: the settings in
/// effect from the Runtime, then the packages each application may name, listed by the program's
/// package reader below the standard-pack root of the configuration the install root selects. A
/// configuration that does not read refuses the row; a game root or a package that does not is a
/// warning beside the answer.
fn standby_line(
    params: Params<'_>,
    place: &Place,
    state_root: &Path,
    connection: Connection<'_>,
) -> Result<Exit, Exit> {
    let client = connect(state_root, connection)?;
    let read = standby::read(&client, text(params, "instance")).map_err(standby_failed)?;
    let reader = package_reader(standby::ROW)?;
    let sources = packs::standard_pack_sources(place.root.as_deref())
        .map_err(|error| cli_line::refused(&error.outcome(), None))?;
    Ok(cli_line::success(
        standby::answer(&read, &sources, reader, switch(params, "all")),
        &Outcome::new(ReceiptCode::RuntimeFactSnapshotCompleted),
    ))
}

/// Workflow #526 standby (since 0.12.200; [`standby::packages`]): `standby packages --root <dir>`: the
/// registered standby packages of one game root, by server, listed by the program's package reader
/// without a Runtime; a root that does not read refuses the row.
fn standby_packages_line(operation: &Operation, params: &Map<String, Value>) -> Result<Exit, Exit> {
    if let Some((further, _)) = further_flags(operation, params).first() {
        return Err(usage(&flag_name(further), ArgumentProblem::Unknown));
    }
    let root = text(Params::of(&operation.name, params), ROOT_PARAM)
        .ok_or_else(|| usage(core_reads::ROOT_FLAG, ArgumentProblem::Required))?;
    let reader = package_reader(standby::PACKAGES_ROW)?;
    let answer = standby::packages(Path::new(root), reader)
        .map_err(|outcome| cli_line::refused(&outcome, None))?;
    Ok(completed(Value::Object(answer)))
}

/// Workflow #526 standby: the program's package reader for the row `row`, which a program without one
/// does not serve.
fn package_reader(row: &str) -> Result<standby::PackageReader, Exit> {
    standby::package_reader().ok_or_else(|| {
        cli_line::failure(
            &cli_line::usage_invalid(Some(row), ArgumentProblem::Unknown),
            Some(standby::NO_READER_TEXT),
        )
    })
}

/// Workflow #526 standby: the line of `standby set` and `standby clear` (since 0.12.205 of `standby
/// here set` and `standby here clear` too): what is in effect afterwards and each key's change beside
/// the request's success code; a refused request its receipt beside the receipt's outcome, which names
/// the rule a package breaks (`standby_problem`).
fn standby_changed(changed: Result<Map<String, Value>, standby::Failure>) -> Result<Exit, Exit> {
    match changed {
        Ok(answer) => Ok(cli_line::success(
            answer,
            &Outcome::new(ReceiptCode::ConfigureSettingsCompleted),
        )),
        Err(standby::Failure::Runtime(error)) => receipt_refused(error),
        Err(failure) => Err(standby_failed(failure)),
    }
}

/// Workflow #526 standby: a read of the settings that answered nothing.
fn standby_failed(failure: standby::Failure) -> Exit {
    match failure {
        standby::Failure::Selector { miss, selector } => selector_missed(miss, &selector),
        standby::Failure::Runtime(error) => client_failed(&error),
        standby::Failure::Alone => cli_line::failure(&failure.outcome(), Some(standby::ALONE_TEXT)),
        standby::Failure::Missing | standby::Failure::Unreadable | standby::Failure::Members(_) => {
            cli_line::refused(&failure.outcome(), None)
        }
    }
}

/// #517 TAKEOVER fix round 1: the takeover id of `handback` and (Realtime S4) `takeover mode`:
/// absent is `required`, text that is no takeover id `not_recognised`.
fn takeover_id(params: Params<'_>) -> Result<takeover::TakeoverId, Exit> {
    let id =
        text(params, "takeover").ok_or_else(|| usage("--takeover", ArgumentProblem::Required))?;
    takeover::TakeoverId::parse(id)
        .ok_or_else(|| usage("--takeover", ArgumentProblem::NotRecognised))
}

/// Realtime S4: the mode of `takeover` and `takeover mode`, `None` when absent; a value that is no
/// text is `wrong_type`, a word other than `normal` and `realtime` `not_recognised`.
fn takeover_mode(params: Params<'_>) -> Result<Option<RealtimeMode>, Exit> {
    match params.get("mode") {
        None => Ok(None),
        Some(Value::String(word)) => takeover::mode_named(word)
            .map(Some)
            .ok_or_else(|| usage("--mode", ArgumentProblem::NotRecognised)),
        Some(_) => Err(usage("--mode", ArgumentProblem::WrongType)),
    }
}

/// The console's live view, the Lab's probe (since 0.12.183; `contracts/lab-two-entries.md` §9.3,
/// "A live view probe"): `live-view probe <inst> [--seconds <n>] [--max-fps <n>] [--edge <edge>]
/// [--window]`.
/// `seconds` out of [`live_view_probe::MIN_SECONDS`] to [`live_view_probe::MAX_SECONDS`],
/// `max_fps` out of 1 to the contract's [`MAX_LIVE_VIEW_FPS`] and a scaled edge out of the
/// contract's [`MIN_LIVE_VIEW_MAX_EDGE`] to [`MAX_LIVE_VIEW_MAX_EDGE`] are `out_of_range`, a
/// number that is no whole number `wrong_type`, an edge that is neither
/// [`live_view_probe::ORIGINAL_EDGE`] nor a whole number `not_recognised`, each before the Runtime
/// is reached. Then the probe on one connection (`live_view_probe::probe`), its clock the monotonic
/// clock: its answer beside `lab_operation_completed`, a failure with what it closed beside it.
/// Since 0.12.205 `window` asks for a device window: its edge is never `original` (`conflicting`), it
/// is asked only of a Runtime that opens one ([`live_view_probe::window_served`]), both before the
/// Runtime is reached, and on a connection of its own, never on one its caller keeps.
fn live_view_probe_line(
    params: Params<'_>,
    place: &Place,
    state_root: &Path,
    connection: Connection<'_>,
) -> Result<Exit, Exit> {
    let seconds = within(
        params,
        "seconds",
        (live_view_probe::MIN_SECONDS, live_view_probe::MAX_SECONDS),
        live_view_probe::DEFAULT_SECONDS,
    )?;
    let max_fps = match unsigned(params, "max_fps")? {
        None => None,
        Some(rate) => Some(
            u32::try_from(rate)
                .ok()
                .filter(|rate| (1..=MAX_LIVE_VIEW_FPS).contains(rate))
                .ok_or_else(|| out_of_range("max_fps", 1, u64::from(MAX_LIVE_VIEW_FPS)))?,
        ),
    };
    let edge = live_view_edge(params)?;
    let window = switch(params, "window");
    if window && edge == Some(LiveViewEdge::Original {}) {
        return Err(usage("--edge", ArgumentProblem::Conflicting));
    }
    let selector = required_text(params, "instance")?;
    let client = if window {
        live_view_probe::window_served(place.root.as_deref())
            .map_err(live_view_probe::Failure::into_exit)?;
        Reached::Made(own_connection(state_root, connection)?)
    } else {
        connect(state_root, connection)?
    };
    let asked = live_view_probe::Asked {
        seconds,
        max_fps,
        edge,
        window,
    };
    let clock = live_view_probe::MonotonicClock::default();
    Ok(
        match live_view_probe::probe(&client, selector, asked, &clock) {
            Ok(answer) => {
                cli_line::success(answer, &Outcome::new(ActingctlCode::LabOperationCompleted))
            }
            Err(failure) => failure.into_exit(),
        },
    )
}

/// The Lab's probe of a device window's control (since 0.12.205; `contracts/lab-two-entries.md` §9.3,
/// "A probe of a window's control"): `live-view control <inst> <x> <y> [--wait-seconds <n>]`. The
/// point is the caller's: without `x` or `y` the row is refused `required`, and no point is made up.
/// `x` and `y` past [`live_view_probe::control::MAX_COORDINATE`] and `wait_seconds` past
/// [`live_view_probe::control::MAX_WAIT_SECONDS`] are `out_of_range`, no whole number from 0
/// `wrong_type`, and the row is refused unless the install root's Runtime gives a window control
/// (`live_view_probe::control::served`), each before the Runtime is reached. Then the row's steps on
/// a connection of its own (`live_view_probe::control::control`): its answer beside
/// `lab_operation_completed`, a failure with what the row did beside its outcome.
///
/// Since 0.12.206 `on_video` taps on the window's live video instead ([`live_view_video_asked`]), and
/// what says only how that is done is refused without it (`conflicting`), never ignored.
fn live_view_control_line(
    params: Params<'_>,
    place: &Place,
    state_root: &Path,
    connection: Connection<'_>,
) -> Result<Exit, Exit> {
    use live_view_probe::control;

    if switch(params, "on_video") {
        let asked = live_view_video_asked(params)?;
        let selector = required_text(params, "instance")?;
        control::video::served(place.root.as_deref())
            .map_err(live_view_probe::Failure::into_exit)?;
        let client = own_connection(state_root, connection)?;
        let clock = live_view_probe::MonotonicClock::default();
        return Ok(
            match control::video::control(&client, selector, asked, &clock) {
                Ok(answer) => {
                    cli_line::success(answer, &Outcome::new(ActingctlCode::LabOperationCompleted))
                }
                Err(failure) => failure.into_exit(),
            },
        );
    }
    let of_the_video = [
        "picture",
        "inset_percent",
        "pause_ms",
        "live_seconds",
        "records_seconds",
    ]
    .into_iter()
    .find(|name| params.contains_key(name))
    .or_else(|| {
        ["corners", "plan"]
            .into_iter()
            .find(|name| switch(params, name))
    });
    if let Some(name) = of_the_video {
        return Err(usage(&flag_name(name), ArgumentProblem::Conflicting));
    }
    let asked = control::Asked {
        x: coordinate(params, "x")?,
        y: coordinate(params, "y")?,
        wait_seconds: within(
            params,
            "wait_seconds",
            (0, control::MAX_WAIT_SECONDS),
            control::DEFAULT_WAIT_SECONDS,
        )?,
    };
    let selector = required_text(params, "instance")?;
    control::served(place.root.as_deref()).map_err(live_view_probe::Failure::into_exit)?;
    let client = own_connection(state_root, connection)?;
    let clock = live_view_probe::MonotonicClock::default();
    Ok(match control::control(&client, selector, asked, &clock) {
        Ok(answer) => {
            cli_line::success(answer, &Outcome::new(ActingctlCode::LabOperationCompleted))
        }
        Err(failure) => failure.into_exit(),
    })
}

/// Since 0.12.206: what `live-view control --on-video` is asked: the one point, a pixel of the
/// window's picture, which the caller must give unless they ask for the `corners`, and the point given
/// with them is `conflicting`, as is the size of its `picture`; the corners' `inset_percent`,
/// `conflicting` without them; and the row's times, each its own default
/// ([`live_view_probe::control::video::Settings`]) when absent and `out_of_range` past its bound. A
/// point off the picture given is `out_of_range`; one without a picture goes on, for only the window
/// can say the size it has to come with. A `plan` takes none of what only a tap has: the wait for the
/// device, the pause after a tap and the time to read its records are `conflicting` with it.
fn live_view_video_asked(
    params: Params<'_>,
) -> Result<live_view_probe::control::video::Asked, Exit> {
    use live_view_probe::control::{DEFAULT_WAIT_SECONDS, MAX_COORDINATE, MAX_WAIT_SECONDS, video};

    let corners = switch(params, "corners");
    let taps = if corners {
        if let Some(point) = ["x", "y"]
            .into_iter()
            .find(|name| params.contains_key(name))
        {
            return Err(usage(&format!("<{point}>"), ArgumentProblem::Conflicting));
        }
        if params.contains_key("picture") {
            return Err(usage("--picture", ArgumentProblem::Conflicting));
        }
        video::Taps::Corners
    } else {
        if params.contains_key("inset_percent") {
            return Err(usage("--inset-percent", ArgumentProblem::Conflicting));
        }
        let picture = live_view_picture(params)?;
        let (right, bottom) = match picture {
            Some((width, height)) => (width - 1, height - 1),
            None => (MAX_COORDINATE, MAX_COORDINATE),
        };
        video::Taps::At {
            x: coordinate_to(params, "x", right)?,
            y: coordinate_to(params, "y", bottom)?,
            picture,
        }
    };
    let plan = switch(params, "plan");
    if plan
        && let Some(name) = ["wait_seconds", "pause_ms", "records_seconds"]
            .into_iter()
            .find(|name| params.contains_key(name))
    {
        return Err(usage(&flag_name(name), ArgumentProblem::Conflicting));
    }
    let wait = (0, MAX_WAIT_SECONDS);
    let default = video::Settings::default();
    Ok(video::Asked {
        taps,
        plan,
        wait_seconds: within(params, "wait_seconds", wait, DEFAULT_WAIT_SECONDS)?,
        settings: video::Settings {
            live_seconds: within(
                params,
                "live_seconds",
                (1, video::MAX_LIVE_SECONDS),
                default.live_seconds,
            )?,
            pause_ms: within(
                params,
                "pause_ms",
                (0, video::MAX_PAUSE_MS),
                default.pause_ms,
            )?,
            inset_percent: within(
                params,
                "inset_percent",
                (0, video::MAX_INSET_PERCENT),
                default.inset_percent,
            )?,
            records_seconds: within(
                params,
                "records_seconds",
                (0, video::MAX_RECORDS_SECONDS),
                default.records_seconds,
            )?,
        },
    })
}

/// Since 0.12.206: the size of the picture the point of `live-view control --on-video` is a pixel of,
/// `<width>x<height>` in whole pixels from 1 to one past the largest coordinate; `None` when absent, any
/// other text `not_recognised`.
fn live_view_picture(params: Params<'_>) -> Result<Option<(u32, u32)>, Exit> {
    const PICTURE: &str = "--picture";
    let Some(value) = params.get("picture") else {
        return Ok(None);
    };
    let text = value
        .as_str()
        .ok_or_else(|| usage(PICTURE, ArgumentProblem::WrongType))?;
    let side = |digits: &str| {
        let side = digits.parse::<u32>().ok()?;
        let whole = digits.bytes().all(|byte| byte.is_ascii_digit());
        let possible = 1..=live_view_probe::control::MAX_COORDINATE + 1;
        (whole && possible.contains(&side)).then_some(side)
    };
    text.split_once('x')
        .and_then(|(width, height)| side(width).zip(side(height)))
        .map(Some)
        .ok_or_else(|| usage(PICTURE, ArgumentProblem::NotRecognised))
}

/// The coordinate `name` of the one point of `live-view control`, a positional the caller must give.
fn coordinate(params: Params<'_>, name: &str) -> Result<u32, Exit> {
    coordinate_to(params, name, live_view_probe::control::MAX_COORDINATE)
}

/// The same, `most` the largest it may be.
fn coordinate_to(params: Params<'_>, name: &str, most: u32) -> Result<u32, Exit> {
    let argument = format!("<{name}>");
    let value = params
        .get(name)
        .ok_or_else(|| usage(&argument, ArgumentProblem::Required))?
        .as_u64()
        .ok_or_else(|| usage(&argument, ArgumentProblem::WrongType))?;
    u32::try_from(value)
        .ok()
        .filter(|value| *value <= most)
        .ok_or_else(|| {
            cli_line::failure(
                &cli_line::usage_invalid(Some(argument.as_str()), ArgumentProblem::OutOfRange)
                    .range_min(0_u64)
                    .range_max(u64::from(most)),
                None,
            )
        })
}

/// The console's live view, the Lab's probe: the edge of `live-view probe`, `None` when absent;
/// [`live_view_probe::ORIGINAL_EDGE`] the device's own size, a whole number the longest edge of a
/// scaled view (given as text, or as a number by `serve`).
fn live_view_edge(params: Params<'_>) -> Result<Option<LiveViewEdge>, Exit> {
    let text = match params.get("edge") {
        None => return Ok(None),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(_) => return Err(usage("--edge", ArgumentProblem::WrongType)),
    };
    if text == live_view_probe::ORIGINAL_EDGE {
        return Ok(Some(LiveViewEdge::Original {}));
    }
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(usage("--edge", ArgumentProblem::NotRecognised));
    }
    let bounds = MIN_LIVE_VIEW_MAX_EDGE..=MAX_LIVE_VIEW_MAX_EDGE;
    match text.parse::<u32>() {
        Ok(max_edge) if bounds.contains(&max_edge) => Ok(Some(LiveViewEdge::Scaled { max_edge })),
        _ => Err(out_of_range(
            "edge",
            u64::from(MIN_LIVE_VIEW_MAX_EDGE),
            u64::from(MAX_LIVE_VIEW_MAX_EDGE),
        )),
    }
}

/// The parameter `name` out of `minimum` to `maximum`: `out_of_range` with the range.
fn out_of_range(name: &str, minimum: u64, maximum: u64) -> Exit {
    let flag = flag_name(name);
    cli_line::failure(
        &cli_line::usage_invalid(Some(flag.as_str()), ArgumentProblem::OutOfRange)
            .range_min(minimum)
            .range_max(maximum),
        None,
    )
}

/// Workflow #467 RPT-1: the whole-number parameter `name`, `default` when it is absent, within
/// `range` (`out_of_range` with the range otherwise).
fn within(params: Params<'_>, name: &str, range: (u64, u64), default: u64) -> Result<u64, Exit> {
    let (minimum, maximum) = range;
    let value = unsigned(params, name)?.unwrap_or(default);
    if (minimum..=maximum).contains(&value) {
        return Ok(value);
    }
    let flag = flag_name(name);
    Err(cli_line::failure(
        &cli_line::usage_invalid(Some(flag.as_str()), ArgumentProblem::OutOfRange)
            .range_min(minimum)
            .range_max(maximum),
        None,
    ))
}

/// Workflow #434 LAB-5C: the words of `codes`, `gap` and `packs`, the offline rows LAB-1 moved
/// with their parsing, as their command in `lab-ops` is given them (`root`: the install root, which
/// only `packs` reads); `None` for another row. Workflow #434 LAB-5B1: built from the row's
/// constant, `core_reads::OFFLINE`.
pub fn offline_words(
    operation: &Operation,
    params: &Map<String, Value>,
    root: Option<&Path>,
) -> Option<Vec<OsString>> {
    let handed = core_reads::OFFLINE
        .iter()
        .find(|handed| handed.row == operation.name)?;
    // No part of an offline row is refused while the words are built: none reads the clock
    // (`Written::SinceNow`, the one part that can be; the slice's test holds it).
    handed_line(
        handed,
        operation,
        Params::of(&operation.name, params),
        root,
        None,
    )
    .ok()
}

/// The operations LAB-1 moved with their parsing, given actingctl's words, on the caller's
/// connection; `None` for another. Workflow #434 LAB-5G1b: those that shape their answer within
/// the caller's budget, `events` and `diagnose` with the caller's cursor binding.
fn dispatched_with_state_root(
    operation: &Operation,
    params: &Map<String, Value>,
    place: &Place,
    state_root: &Path,
    caller: &Caller<'_>,
) -> Option<Exit> {
    let argv = match handed_words(operation, params, place.root.as_deref(), state_root)? {
        Ok(argv) => argv,
        Err(exit) => return Some(exit),
    };
    let detail = cli_line::detail().unwrap_or(Detail::Full);
    let (connection, budget, cursor) = (caller.connection, caller.budget, caller.cursor);
    let exit = match operation.name.as_str() {
        "status" => overview::dispatch_within(&argv, connection, budget),
        "summary" => routine_summary::dispatch_within(&argv, detail, connection, budget),
        "events" => events::dispatch_within(&argv, connection, budget, cursor),
        "runs" => run_list::dispatch_within(&argv, connection, budget),
        "run evidence" => run_evidence::dispatch_within(&argv, connection, budget),
        "diagnose" => diagnose::dispatch_within(&argv, connection, budget, cursor),
        // Workflow #434 LAB-5C: `remedy set`'s rows given inline go beside its words.
        "remedy set" => match Params::of(&operation.name, params).get("rows") {
            Some(rows) => remedy::dispatch_rows_on(&argv, rows, detail, connection),
            None => remedy::dispatch_on(&argv, detail, connection),
        },
        // Workflow #434 LAB-5G1b: the read within the caller's budget; `remedy lift` has none.
        "remedy" => remedy::dispatch_within(&argv, detail, connection, budget),
        "remedy lift" => remedy::dispatch_on(&argv, detail, connection),
        // The coordinator's rulings of 12-20 on the kept session, item 8 (0.12.183): `out` is the
        // file to write, or MCP's export directory ([`frame_export`]).
        "frame" => observe_export::dispatch_to(&argv, connection, frame_export(budget)),
        "preset" | "preset set" => perf_preset::dispatch_on(&argv, detail, connection),
        "evidence mark-seen" => evidence_read::dispatch_on(&argv, detail, connection),
        "devices" => devices::dispatch_on(&argv, place.root.as_deref(), connection),
        // Workflow #513 hot slice 6: the file written, the Runtime that runs there takes it in use.
        "devices bind" | "devices unbind" => {
            devices::dispatch_live(&argv, &|root: Option<&Path>| {
                binding_apply::ask(root.or(place.root.as_deref()), state_root, connection)
            })
        }
        _ => return None,
    };
    Some(dispatched(exit))
}

/// The coordinator's rulings of 12-20 on the kept session, item 8 (0.12.183): where `frame` with
/// `out` writes its frame, by its caller. A caller that gives an answer budget is the Lab's MCP
/// server, which gives `out` itself (its export directory; `ac_frame` takes no `out`): the frame
/// goes into that directory as `<sha256 hex>.png`, as before. Every other caller gives none
/// (actinglab's command line and `serve --stdio`), and `out` is the path its user gave: the frame
/// is written to that file, or (the change of 12-20) into it as before when it is a folder that
/// exists (`observe_export::written`).
pub fn frame_export(budget: Option<&Budget<'_>>) -> observe_export::ExportTo {
    match budget {
        Some(_) => observe_export::ExportTo::Directory,
        None => observe_export::ExportTo::File,
    }
}

/// Workflow #434 LAB-5C: the words a row LAB-1 moved with its parsing gives its command in
/// `lab-ops` (actingctl's words for the row's parameters), built apart from the run so that a test
/// reads what a row hands on; `root` is the install root, `state_root` the state root. `None` for
/// a row served here with its parameters; a parameter refused while the words are built is its
/// line. `remedy set`'s rows given inline are no word: they go beside the words. Workflow #434
/// LAB-5B1: built from the row's constant, `core_reads::HANDED`; `frame` hands words only with
/// `out` (without it, it is served here). #398 DB-1: `devices bind` with `config` hands neither
/// `state_root` nor, since fix round 1, `root` ([`candidate_words`]). #398 DB-2: nor does
/// `devices` with `config`; `devices` with `root` hands that root in place of the module's.
pub fn handed_words(
    operation: &Operation,
    params: &Map<String, Value>,
    root: Option<&Path>,
    state_root: &Path,
) -> Option<Result<Vec<OsString>, Exit>> {
    if let Some(words) = candidate_words(operation, params) {
        return Some(words);
    }
    let handed = core_reads::HANDED
        .iter()
        .find(|handed| handed.row == operation.name)?;
    let params = Params::of(&operation.name, params);
    if let Some(only_with) = handed.only_with
        && !params.contains_key(only_with)
    {
        return None;
    }
    // #398 DB-2: `devices` takes one `--root`: the one the call names stands for the module's.
    let root = if operation.name == DEVICES && params.contains_key(ROOT_PARAM) {
        None
    } else {
        root
    };
    Some(handed_line(
        handed,
        operation,
        params,
        root,
        Some(state_root),
    ))
}

/// #398 DB-2 (`contracts/device-binding.md`, "Choosing a device"): the words `devices` gives its
/// command where the program's place locates no state root (a root whose configuration is not
/// selected yet, an installer's root that holds only its tools): the row's command line without the
/// module's state root and without its root, so that `devices` lists with the adb of the root the
/// call names (`root`), else of the root its program runs from by its place, reads no binding and
/// says so (`bindings_unread`). The place's own refusal is then not the answer: a listing needs no
/// state root; fix round 1: it is the cause `bindings_unread` carries ([`answer`] hands it to
/// `devices::dispatch_unlocated`). `None` for every other row, which answers the place's refusal
/// as before.
pub fn unlocated_words(
    operation: &Operation,
    params: &Map<String, Value>,
) -> Option<Result<Vec<OsString>, Exit>> {
    if operation.name != DEVICES {
        return None;
    }
    let handed = core_reads::HANDED
        .iter()
        .find(|handed| handed.row == operation.name)?;
    Some(handed_line(
        handed,
        operation,
        Params::of(&operation.name, params),
        None,
        None,
    ))
}

/// #398 DB-1 (`contracts/device-binding.md`, "Choosing a device"): the words `devices bind` gives
/// its command against a candidate configuration (its `config` given): the row's command line
/// without the module's state root, since the binding goes into the state root the candidate names
/// (`devices::bind_candidate`), so that a root whose configuration is not switched in yet, and
/// whose state root cannot be located, binds too. Fix round 1: without the module's root either; a
/// `--root` the command line gives is handed on (`Part::Further`; since #398 DB-2 fix round 1 the row's
/// parameter `root`, in the same place), and without it `devices` takes the root its program runs
/// from by its place. `None` for every other call. #398 DB-2: `devices` with `config`
/// the same way, listing the bindings of the state root the candidate names (its `root` written
/// as its row writes it).
fn candidate_words(
    operation: &Operation,
    params: &Map<String, Value>,
) -> Option<Result<Vec<OsString>, Exit>> {
    if operation.name != DEVICES_BIND && operation.name != DEVICES {
        return None;
    }
    let params = Params::of(&operation.name, params);
    if !params.contains_key(CANDIDATE) {
        return None;
    }
    let handed = core_reads::HANDED
        .iter()
        .find(|handed| handed.row == operation.name)?;
    Some(handed_line(handed, operation, params, None, None))
}

/// Workflow #434 LW-1 (register §1.435): the refusal the parser of a handed command line gives
/// `argv` (as [`handed_words`] or [`offline_words`] built it), if any, without running the command:
/// its words and flags read as the command reads them before it connects, nothing connected, read
/// or written (`inline`: `remedy set`'s rows go beside the words). A front's test walks every
/// property of every tool of the core rows handed so through it. A command line no parser of this
/// crate reads is refused as its first word, `unknown`, as [`answer`] refuses a word no command
/// takes; an empty one `required`. Fix round 1: test builds and the feature `test-hooks` only (the
/// MCP server's dev-dependency turns it on for its gate); a production build has none.
#[cfg(any(test, feature = "test-hooks"))]
pub fn handed_refusal(argv: &[OsString], inline: bool) -> Option<Outcome> {
    let Some(first) = argv.first() else {
        return Some(cli_line::usage_invalid(None, ArgumentProblem::Required));
    };
    let command = first.to_string_lossy();
    match &*command {
        "codes" => code_lookup::parse_refusal(argv),
        capability_gap::COMMAND => capability_gap::parse_refusal(argv),
        "packs" => packs::parse_refusal(argv),
        "overview" => overview::parse_refusal(argv),
        routine_summary::COMMAND => routine_summary::parse_refusal(argv),
        events::COMMAND => events::cli_request(&argv[1..])
            .err()
            .map(|error| error.outcome()),
        "runs" => run_list::parse_refusal(argv),
        run_evidence::COMMAND => run_evidence::parse_refusal(argv),
        "diagnose" => diagnose::parse_refusal(argv),
        remedy::COMMAND => remedy::parse_refusal(argv, inline),
        "observe" => observe_export::parse_refusal(argv),
        perf_preset::COMMAND => perf_preset::parse_refusal(argv),
        evidence_read::COMMAND => evidence_read::parse_refusal(argv),
        devices::COMMAND => devices::parse_refusal(argv),
        other => Some(cli_line::usage_invalid(
            Some(other),
            ArgumentProblem::Unknown,
        )),
    }
}

/// Workflow #434 LAB-5B1: the command line the row's constant `handed` gives for `params`: the
/// command's words, then each part in its place (the state root when there is one, the install
/// root when the program runs from one); a parameter refused while it is written is its line.
fn handed_line(
    handed: &Handed,
    operation: &Operation,
    params: Params<'_>,
    root: Option<&Path>,
    state_root: Option<&Path>,
) -> Result<Vec<OsString>, Exit> {
    let mut argv = Argv::new(handed.command);
    for part in handed.parts {
        match *part {
            Part::Param(name, written) => argv.param(params, name, written)?,
            Part::StateRoot => {
                if let Some(state_root) = state_root {
                    argv.state_root(state_root);
                }
            }
            Part::Root => {
                if let Some(root) = root {
                    argv.flag(core_reads::ROOT_FLAG, root);
                }
            }
            // Workflow #434 LAB-5A fix 1: the members a command line hands on undeclared
            // (`words::KEPT_FLAGS`), as the row's further flags went before. #398 DB-2 fix round 1:
            // `devices bind`'s `--root`, one of them before, is the row's parameter `root` now.
            Part::Further => argv.further(operation, params.map()),
        }
    }
    Ok(argv.0)
}

/// The other operations, called with their parameters on `client`. Workflow #434 LAB-5G1b:
/// `facts`, `config`, `schedule` and (since 0.12.197) `frames` shape their answer within the
/// caller's `budget`.
fn served(
    name: &str,
    params: Params<'_>,
    client: &RuntimeClient,
    budget: Option<&Budget<'_>>,
) -> Result<Exit, Exit> {
    Ok(match name {
        "facts" => {
            let prefix = text(params, "prefix").map(str::to_owned);
            let request = match (
                switch(params, "config"),
                switch(params, "program"),
                text(params, "instance"),
            ) {
                (true, false, None) => facts::FactsRequest::Config,
                (false, true, None) => facts::FactsRequest::Program { key_prefix: prefix },
                (false, false, Some(selector)) => facts::FactsRequest::Instance {
                    selector: selector.to_owned(),
                    key_prefix: prefix,
                },
                (false, false, None) => return Err(usage("<instance>", ArgumentProblem::Required)),
                _ => return Err(usage("--program", ArgumentProblem::Conflicting)),
            };
            let code = match request {
                facts::FactsRequest::Config => ActingctlCode::RuntimeConfigReported,
                facts::FactsRequest::Program { .. } => ActingctlCode::RuntimeFactsReported,
                facts::FactsRequest::Instance { .. } => ActingctlCode::InstanceFactsReported,
            };
            facts_line(client, &request, code, budget)?
        }
        "config" => facts_line(
            client,
            &facts::FactsRequest::Config,
            ActingctlCode::RuntimeConfigReported,
            budget,
        )?,
        "schedule" => {
            let explanation =
                schedule::explanation(client, text(params, "instance")).map_err(|failure| {
                    match failure {
                        schedule::Failure::Runtime(error) => client_failed(&error),
                        schedule::Failure::Selector { miss, selector } => {
                            selector_missed(miss, &selector)
                        }
                    }
                })?;
            // Workflow #434 LAB-5G1b: whole without a budget, as before; with one, its candidate
            // rows cut to it.
            match serde_json::to_value(&explanation) {
                Ok(answer) => cli_line::success(
                    cli_line::members(schedule::within_budget(answer, budget), RESULT_MEMBER),
                    &Outcome::new(ActingctlCode::RuntimeScheduleReported),
                ),
                Err(error) => output_failed(&error),
            }
        }
        "run show" => {
            let id = required_text(params, "id")?;
            let key = run_show::by_request_id(id)
                .or_else(|| run_show::by_run_id(id))
                .ok_or_else(|| usage("<id>", ArgumentProblem::NotRecognised))?;
            let status = run_show::read(client, key).map_err(|error| client_failed(&error))?;
            // Workflow #482 6a: an ended run's unresolved readings, from its diagnostic stream.
            let readings = unresolved_readings::read(client, &status);
            let mut answered = run_show::answer_with(&status, &readings);
            // Workflow #285 R9a: what was reclaimed of an ended run's records, asked last.
            let ended = status.run_id.filter(|_| !run_show::may_change(&status));
            reclaimed::read(client, ended).insert(&mut answered, ended);
            completed(answered)
        }
        "material" => match material_read(params.map())? {
            MaterialRead::Text {
                reference,
                offset,
                max_bytes,
            } => {
                let found = material::parse_ref(reference)
                    .and_then(|(position, artifact_id)| {
                        material::resolve(client, position, artifact_id)
                    })
                    .and_then(|found| {
                        material::read_text(client, &found, offset, max_bytes, &|_: &Value| true)
                    })
                    .map_err(material_failed)?;
                completed(found)
            }
            // Workflow #434 LAB-5C: the whole material, read within the CLI's read budget (as
            // `frame --out` reads its frame) and written into `out`.
            MaterialRead::Whole { reference, out } => {
                let found = material::parse_ref(reference)
                    .and_then(|(position, artifact_id)| {
                        material::resolve(client, position, artifact_id)
                    })
                    .map_err(material_failed)?;
                let deadline = Instant::now() + observe_export::READ_BUDGET;
                let bytes = material::read_whole(client, &found, deadline, &|| true)
                    .map_err(material_failed)?;
                material_written(
                    &out,
                    &found.artifact.sha256,
                    found.artifact.kind.extension(),
                    &bytes,
                )
            }
        },
        "targets" => targets_view(params, client, crate::locate::program_root())?,
        "targets set" => {
            let alias = alias_of(client, required_text(params, "instance")?)?;
            let document = match (text(params, "file"), params.get("targets")) {
                (Some(file), None) => targets::read_document(Path::new(file)).map_err(|problem| {
                    cli_line::refused(
                        &problem.attach(
                            Outcome::new(ActingctlCode::ResourceTargetsFileInvalid).path(file),
                        ),
                        Some("the policy file is unreadable, empty, larger than 65536 bytes or not UTF-8"),
                    )
                })?,
                (None, Some(Value::Array(list))) => {
                    let view =
                        targets::view(client, &alias).map_err(|error| client_failed(&error))?;
                    let valid_until = match unsigned(params, "valid_days")? {
                        Some(days) if (1..=targets::MAX_VALID_DAYS).contains(&days) => Some(
                            targets::valid_until(days).ok_or_else(|| {
                                cli_line::refused(
                                    &Outcome::new(ActingctlCode::ClockUnavailable),
                                    None,
                                )
                            })?,
                        ),
                        Some(_) => {
                            return Err(cli_line::failure(
                                &cli_line::usage_invalid(
                                    Some("--valid-days"),
                                    ArgumentProblem::OutOfRange,
                                )
                                .range_min(1_u64)
                                .range_max(targets::MAX_VALID_DAYS),
                                None,
                            ));
                        }
                        None => None,
                    };
                    targets::document(&view, valid_until, list)
                        .map_err(|outcome| cli_line::refused(&outcome, None))?
                }
                (None, Some(_)) => return Err(usage("--targets", ArgumentProblem::WrongType)),
                (Some(_), Some(_)) => {
                    return Err(usage("--targets", ArgumentProblem::Conflicting));
                }
                (None, None) => return Err(usage("<file>", ArgumentProblem::Required)),
            };
            match targets::apply(client, document) {
                Ok(applied) => cli_line::success(
                    targets::applied_answer(&applied).map_err(|error| output_failed(&error))?,
                    &Outcome::new(ActingctlCode::ResourceTargetsApplied),
                ),
                Err(error) => receipt_refused(error)?,
            }
        }
        "frame" => {
            let alias = alias_of(client, required_text(params, "instance")?)?;
            let frame =
                observe_export::observe(client, &alias).map_err(|error| client_failed(&error))?;
            reported(&frame, ActingctlCode::InstanceObserved)
        }
        "frames" => {
            let alias = alias_of(client, required_text(params, "instance")?)?;
            let count = match unsigned(params, "count")? {
                Some(count) => Some(
                    u16::try_from(count)
                        .map_err(|_| usage("--count", ArgumentProblem::OutOfRange))?,
                ),
                None => None,
            };
            let interval = duration(params, "interval")?.map(millis);
            let spec = frames::spec(count, interval)
                .ok_or_else(|| usage("--count", ArgumentProblem::OutOfRange))?;
            let captured =
                frames::capture(client, &alias, spec).map_err(|error| client_failed(&error))?;
            // Since 0.12.197: without the request's ledger records, which are counted; past the
            // caller's budget written whole, the frames too.
            let answer = frames::answer(&captured).map_err(|error| output_failed(&error))?;
            cli_line::success(
                frames::line_members(answer, budget),
                &Outcome::new(ActingctlCode::InstanceFramesCaptured),
            )
        }
        "discover" => {
            let discovery = emulators::discover(client).map_err(|error| client_failed(&error))?;
            let members = serde_json::to_value(&discovery)
                .map(|value| cli_line::members(value, RESULT_MEMBER))
                .map_err(|error| output_failed(&error))?;
            cli_line::success(
                members,
                &Outcome::new(ActingctlCode::InstancesDiscovered)
                    .count(discovery.instances().len()),
            )
        }
        "pause" => {
            let alias = optional_alias(client, params)?;
            let reason = SchedulingPauseReason::new(
                text(params, "reason").unwrap_or(scheduling::CLI_PAUSE_REASON),
            )
            .map_err(|_| usage("--reason", ArgumentProblem::NotRecognised))?;
            let drain = millis(duration(params, "drain")?.unwrap_or(DEFAULT_DRAIN));
            if !(MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS..=MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS)
                .contains(&drain)
            {
                return Err(cli_line::failure(
                    &cli_line::usage_invalid(Some("--drain"), ArgumentProblem::OutOfRange)
                        .range_min(MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS)
                        .range_max(MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS),
                    None,
                ));
            }
            // #480 PG-2c: a person's or an agent's pause, `stand` always.
            let paused =
                scheduling::pause_standing(client, scheduling::pause_scope(alias), reason, drain)
                    .map_err(|error| client_failed(&error))?;
            reported_pause(&paused, client.runtime_info().owner_epoch())?
        }
        "resume" => {
            // Since 0.12.186: the pause as an answer of the Lab showed it, handed back whole; a value
            // that names none is refused before the instance is resolved or anything is lifted.
            let expected = params
                .get("expect")
                .map(scheduling::pause_expectation)
                .transpose()
                .map_err(|refused| cli_line::failure(&refused.outcome(), Some(EXPECT_TEXT)))?;
            let scope = scheduling::pause_scope(optional_alias(client, params)?);
            // #480 PG-2d: the result with the receipt's outcome, whose cause the answer carries.
            // #479 PERSON fix round 1: `dealt_with`, a person's word that the page the instance
            // waits on is dealt with, also ends its wait for a person.
            let resumed = match (switch(params, "dealt_with"), expected) {
                (true, expected) => scheduling::resume_dealt_with_as(client, scope, expected),
                (false, Some(expected)) => scheduling::resume_expected_as(client, scope, expected),
                (false, None) => scheduling::resume_as(client, scope),
            }
            .map_err(|error| client_failed(&error))?;
            reported_with_cause(
                result_members(&resumed.result)?,
                &resumed.outcome,
                ActingctlCode::RuntimeSchedulingResumed,
            )
        }
        "config set" | "config clear" => {
            let action = if name == "config set" { "set" } else { "clear" };
            let member = if name == "config set" {
                "changes"
            } else {
                "keys"
            };
            let changes =
                configure::word_changes(action, &list_of(params, member).unwrap_or_default())
                    .ok_or_else(|| usage(&format!("<{member}>"), ArgumentProblem::NotRecognised))?;
            let expected = unsigned(params, "expected_version")?;
            match client.configure_settings(changes, expected) {
                Ok(configured) => cli_line::success(
                    configure::configured_answer(&configured)
                        .map_err(|error| output_failed(&error))?,
                    &Outcome::new(ActingctlCode::ConfigSettingsChanged),
                ),
                Err(error) => receipt_refused(error)?,
            }
        }
        "monitor set" => {
            let alias = alias_of(client, required_text(params, "instance")?)?;
            let recover = match params.get("recover") {
                None => false,
                Some(Value::Bool(recover)) => *recover,
                Some(_) => return Err(usage("--recover", ArgumentProblem::WrongType)),
            };
            let policy = configure::monitor_policy(
                duration(params, "interval")?.map(millis),
                text(params, "expect").map(str::to_owned),
                recover,
            )
            .ok_or_else(|| usage("--interval", ArgumentProblem::OutOfRange))?;
            let status = configure::set_monitor(client, &alias, policy)
                .map_err(|error| client_failed(&error))?;
            reported(&status, ActingctlCode::MonitorPolicySet)
        }
        "monitor clear" => {
            let alias = alias_of(client, required_text(params, "instance")?)?;
            let status =
                configure::clear_monitor(client, &alias).map_err(|error| client_failed(&error))?;
            reported(&status, ActingctlCode::MonitorPolicyCleared)
        }
        "offset" => {
            let task = required_text(params, "task")?;
            let offset = params
                .get("ms")
                .and_then(Value::as_i64)
                .ok_or_else(|| usage("<ms>", ArgumentProblem::Required))?;
            let alias = optional_alias(client, params)?;
            let published = scheduling::offset(client, task, offset, alias.as_deref()).map_err(
                |failure| match failure {
                    scheduling::OffsetFailure::Runtime(error) => client_failed(&error),
                    scheduling::OffsetFailure::InstanceUnknown(alias) => {
                        selector_missed(SelectorMiss::Unknown, &alias)
                    }
                    scheduling::OffsetFailure::ScopeAmbiguous => cli_line::refused(
                        &Outcome::new(ActingctlCode::TaskOffsetScopeAmbiguous),
                        Some("the registered instances do not name exactly one configured game; give the instance"),
                    ),
                    scheduling::OffsetFailure::Invalid(error) => cli_line::refused(
                        &Outcome::new(actingcommand_contract::codes::SharedCode::PriorityOffsetInvalid)
                            .caused_by(Outcome::new(error.code())),
                        Some("the task identifier cannot form a priority offset fact"),
                    ),
                    scheduling::OffsetFailure::Clock => cli_line::refused(
                        &Outcome::new(ActingctlCode::ClockUnavailable),
                        Some("the system clock is before the Unix epoch or out of range"),
                    ),
                },
            )?;
            cli_line::success(
                published.answer().map_err(|error| output_failed(&error))?,
                &Outcome::new(ActingctlCode::TaskOffsetPublished),
            )
        }
        "facts publish" => {
            let file = required_text(params, "file")?;
            let observation = fact_publish::read_observation(Path::new(file)).map_err(|problem| {
                cli_line::refused(
                    &problem.attach(Outcome::new(ActingctlCode::ActingctlFactRecordInvalid).path(file)),
                    Some("the fact observation file is unreadable, larger than its bound or invalid"),
                )
            })?;
            let event_id = fact_publish::publish(client, observation)
                .map_err(|error| client_failed(&error))?;
            let mut members = Map::new();
            members.insert(
                "event_id".to_owned(),
                serde_json::to_value(event_id).map_err(|error| output_failed(&error))?,
            );
            cli_line::success(members, &Outcome::new(ActingctlCode::AgentFactsPublished))
        }
        "emu start" | "emu stop" | "emu restart" => {
            let word = name.trim_start_matches("emu ");
            let action = emulators::action(word)
                .ok_or_else(|| usage(word, ArgumentProblem::NotRecognised))?;
            let alias = alias_of(client, required_text(params, "instance")?)?;
            match duration(params, "wait")? {
                None => {
                    let controlled = emulators::control(client, &alias, action)
                        .map_err(|error| client_failed(&error))?;
                    reported(&controlled, ActingctlCode::InstanceEmulatorControlled)
                }
                Some(wait) => match emulators::control_within(client, alias, action, wait)
                    .map_err(|error| client_failed(&error))?
                {
                    emulators::Bounded::Controlled(controlled) => {
                        reported(&controlled, ActingctlCode::InstanceEmulatorControlled)
                    }
                    emulators::Bounded::Expired { correlation_id } => expired(
                        ContractLocation::ControlEmulatorInstance,
                        wait,
                        None,
                        correlation_id,
                    ),
                },
            }
        }
        "emu selfcheck" => {
            let alias = alias_of(client, required_text(params, "instance")?)?;
            let accept_name = text(params, "accept_name");
            let result = emulators::self_check(client, &alias, accept_name)
                .map_err(|error| client_failed(&error))?;
            let outcome = emulators::self_check_failure(&result)
                .unwrap_or_else(|| Outcome::new(ActingctlCode::InstanceSelfCheckReported));
            let mut members = serde_json::to_value(&result)
                .map(|value| cli_line::members(value, RESULT_MEMBER))
                .map_err(|error| output_failed(&error))?;
            // A stopped emulator cannot pass its check, but accepting its name already
            // succeeded if the Runtime returned the check itself.
            if accept_name.is_some() {
                members.insert("name_accepted".to_owned(), Value::Bool(true));
            }
            cli_line::success(members, &outcome)
        }
        "wake-test" => {
            let to = required_text(params, "channel")?;
            let queued = wake_test::queue(client, to, text(params, "instance"))
                .map_err(|error| client_failed(&error))?;
            reported(&queued, ActingctlCode::AgentWakeTestQueued)
        }
        "task stop" => task_stop(params, client)?,
        "pack-schedule" => pack_schedule_view(params, client)?,
        "pack-schedule set" => pack_schedule_set(params, client)?,
        // Workflow #463 V3: one application's goals, read and set by name.
        "goals" => goals_view(params, client, crate::locate::program_root())?,
        "goals get" => goals_get(params, client, crate::locate::program_root())?,
        "goals set" => goals_edit(params, client, GoalChange::Set)?,
        "goals clear" => goals_edit(params, client, GoalChange::Clear)?,
        // POOL-VIEW: one application's pools read now, cut to the caller's budget, never written
        // to a file.
        "pools" => pools_view(params, client, budget)?,
        // Workflow #515 FOCUS-READ: what is in front of an instance's device now, whole.
        "foreground" => foreground_view(params, client)?,
        // Workflow #526 standby: the package an idle application rests by, named and cleared.
        "standby set" => standby_changed(standby::set(
            client,
            required_text(params, "instance")?,
            required_text(params, "package")?,
            unsigned(params, "expected_version")?,
        ))?,
        "standby clear" => standby_changed(standby::clear(
            client,
            required_text(params, "instance")?,
            unsigned(params, "expected_version")?,
        ))?,
        // Workflow #526 rest here (since 0.12.205): the application a shared device rests on, named
        // and cleared.
        "standby here set" => standby_changed(standby::rest_here(
            client,
            required_text(params, "instance")?,
            unsigned(params, "expected_version")?,
        ))?,
        "standby here clear" => standby_changed(standby::rest_nowhere(
            client,
            required_text(params, "instance")?,
            unsigned(params, "expected_version")?,
        ))?,
        "run start" => run_start(params, client)?,
        "run stop" => run_stop(params, client)?,
        "reset" => {
            let alias = alias_of(client, required_text(params, "instance")?)?;
            let reset = client
                .safe_reset(&alias)
                .map_err(|error| client_failed(&error))?;
            reported(&reset, ActingctlCode::InstanceResetDone)
        }
        "drill" => {
            let selector = required_text(params, "instance")?;
            let drill = ladder_drill::drill(
                client,
                selector,
                ladder_drill::mode(switch(params, "device")),
            )
            .map_err(|failure| match failure {
                ladder_drill::Failure::Selector { miss, selector } => {
                    selector_missed(miss, &selector)
                }
                ladder_drill::Failure::Runtime(error) => client_failed(&error),
            })?;
            reported(&drill, ActingctlCode::RecoveryLadderDrillQueued)
        }
        other => {
            return Err(cli_line::failure(
                &cli_line::usage_invalid(Some(other), ArgumentProblem::Unknown),
                None,
            ));
        }
    })
}

/// Workflow #429 R-6: `task stop <inst> <request> [--wait]`, `StopInstanceRun`: the Runtime stops
/// the run and resets the device itself, with the run's own lease. The answer is the stop and its
/// receipt's outcome, which carries a failed reset's failure as its cause; a refusal (a run no
/// client may stop, with `run_origin`) is the refused receipt beside its outcome.
fn task_stop(params: Params<'_>, client: &RuntimeClient) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let (request_id, wait) = stop_target(params.map())?;
    let stopped = match client.stop_instance_run(&alias, request_id, wait) {
        Ok(stopped) => stopped,
        Err(error) => return receipt_refused(error),
    };
    let members = serde_json::to_value(stopped.stopped)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(members, &stopped.outcome))
}

/// Workflow #429 R-6: the run `task stop` names (`request`) and how long the stop waits for its
/// end (`wait`; absent: it answers at once, `wait_ms` 0), the same from the command line's words
/// and from a `serve --stdio` line.
pub fn stop_target(params: &Map<String, Value>) -> Result<(RequestId, Duration), Exit> {
    let params = Params::of(TASK_STOP, params);
    let id = required_text(params, "request")?;
    let request_id = serde_json::from_value::<RequestId>(Value::String(id.to_owned()))
        .map_err(|_| usage("<request>", ArgumentProblem::NotRecognised))?;
    let wait = duration(params, "wait")?.unwrap_or(Duration::ZERO);
    Ok((request_id, wait))
}

/// Workflow #429 R-8: `pack-schedule <inst>`, `PackScheduleView`: each scope's pack schedule list
/// version and, per task package of the instance's tasks, whether it is schedulable now and which
/// layer decided, beside the read's success code; a refusal is the client's failure.
fn pack_schedule_view(params: Params<'_>, client: &RuntimeClient) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let view = client
        .pack_schedule_view(&alias)
        .map_err(|error| client_failed(&error))?;
    let members = serde_json::to_value(view)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        members,
        &Outcome::new(ReceiptCode::PackScheduleViewCompleted),
    ))
}

/// Workflow #429 R-8: `pack-schedule set <scope> <package_id> --rows <json> [--expected-version]`,
/// `EditPackSchedule`: one package's rows of one scope's list replaced (`--rows []` withdraws
/// them), compared with the list's version when one is given (`0`: the scope has no list yet).
/// The answer is the edit (the list's version after it, the next `--expected-version`, and its
/// event) beside the edit's success code; a refusal is the refused receipt beside its outcome.
fn pack_schedule_set(params: Params<'_>, client: &RuntimeClient) -> Result<Exit, Exit> {
    let scope = match pack_schedule_scope(required_text(params, "scope")?)? {
        ScheduleScope::Instance(selector) => actingcommand_contract::FactScope::Instance {
            instance_id: alias_of(client, selector)?,
        },
        ScheduleScope::Server(server_id) => actingcommand_contract::FactScope::Server {
            server_id: server_id.to_owned(),
        },
        ScheduleScope::Game(game_id) => actingcommand_contract::FactScope::Game {
            game_id: game_id.to_owned(),
        },
    };
    let package_id = required_text(params, "package_id")?;
    let rows = pack_schedule_rows(params.map())?;
    let expected_version = unsigned(params, "expected_version")?;
    let edited = match client.edit_pack_schedule(scope, package_id, rows, expected_version) {
        Ok(edited) => edited,
        Err(error) => return receipt_refused(error),
    };
    let members = serde_json::to_value(edited)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        members,
        &Outcome::new(ReceiptCode::EditPackScheduleCompleted),
    ))
}

/// Workflow #338 R5: `targets <inst>`, `ResourceTargetView`: what the instance can target and the
/// policy it holds. Workflow #522 BOOK-B5-2: beside it what the application's resource book says of
/// the pools it names, by a second read of a Runtime whose manifest in the program root `root`
/// answers it (`pools::books_beside`).
pub(crate) fn targets_view(
    params: Params<'_>,
    client: &RuntimeClient,
    root: Result<PathBuf, Outcome>,
) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let view = targets::view(client, &alias).map_err(|error| client_failed(&error))?;
    let mut members = serde_json::to_value(&view)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    let named = targets::named_pools(&view);
    pools::books_beside(client, &alias, root, &named, &mut members)
        .map_err(|error| output_failed(&error))?;
    Ok(completed(Value::Object(members)))
}

/// Workflow #463 V3: `goals <inst> [--package <package_id>]`, `GoalView`: the application's goal
/// page, every entry with its value, its default and whether it is in effect, beside the read's
/// success code; with `--package`, only the entries of the variables that package declares and its
/// remedy parameters. A refusal is the client's failure. Workflow #522 BOOK-B5-2: beside the page
/// what the application's resource book says of the pools it names, as [`targets_view`] puts it.
pub(crate) fn goals_view(
    params: Params<'_>,
    client: &RuntimeClient,
    root: Result<PathBuf, Outcome>,
) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let mut view = client
        .goal_view(&alias)
        .map_err(|error| client_failed(&error))?;
    if let Some(package_id) = text(params, "package") {
        view.entries.retain(|entry| {
            entry
                .packages
                .iter()
                .any(|declaring| declaring == package_id)
        });
        view.remedy_parameters
            .retain(|parameter| parameter.package_id == package_id);
    }
    let mut members = serde_json::to_value(&view)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    let mut named = targets::named_pools(&view.targets);
    named.extend(view.entries.iter().filter_map(pool_of_entry));
    pools::books_beside(client, &alias, root, &named, &mut members)
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        members,
        &Outcome::new(ReceiptCode::GoalViewCompleted),
    ))
}

/// Workflow #522 BOOK-B5-2: the pool a resource entry of the goal page shows.
fn pool_of_entry(entry: &actingcommand_contract::GoalViewEntry) -> Option<&str> {
    entry
        .resource
        .as_ref()
        .map(|resource| resource.pool.as_str())
}

/// Workflow #463 V3: `goals get <inst> <name>`, `GoalView`: the page's one entry of that name (or
/// the stored value of that name no entry offers any more, as `orphan`), with the page's version
/// and (fix round 2) its declaration state, beside the read's success code. A name the page does
/// not hold is refused as `<name>` `not_recognised`; a refusal of the read is the client's
/// failure. Fix round 2 (#1731, item 4): a page that lists nothing because it is not checked
/// (`not_checked_yet`, `root_failing`, `no_schedule`) answers its state with its word, as `goals`
/// does, and no entry: nothing is known of the name, so it is not refused as not recognised.
/// Workflow #522 BOOK-B5-2: beside a resource entry what the application's resource book says of its
/// pool, as [`targets_view`] puts it; any other entry names no pool, and nothing more is read.
pub(crate) fn goals_get(
    params: Params<'_>,
    client: &RuntimeClient,
    root: Result<PathBuf, Outcome>,
) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let name = required_text(params, "name")?;
    let view = client
        .goal_view(&alias)
        .map_err(|error| client_failed(&error))?;
    let mut members = Map::new();
    members.insert(
        "instance_alias".to_owned(),
        Value::from(view.instance_alias.clone()),
    );
    members.insert("version".to_owned(), Value::from(view.version));
    let declaration =
        serde_json::to_value(&view.declaration).map_err(|error| output_failed(&error))?;
    members.insert("declaration".to_owned(), declaration);
    if matches!(
        view.declaration.state,
        actingcommand_contract::GoalDeclarationRead::NotCheckedYet
            | actingcommand_contract::GoalDeclarationRead::RootFailing
            | actingcommand_contract::GoalDeclarationRead::NoSchedule
    ) {
        return Ok(cli_line::success(
            members,
            &Outcome::new(ReceiptCode::GoalViewCompleted),
        ));
    }
    let entry = view.entries.iter().find(|entry| entry.name == name);
    let found = match entry {
        Some(entry) => serde_json::to_value(entry).map(|entry| ("entry", entry)),
        None => match view.orphans.iter().find(|orphan| orphan.name == name) {
            Some(orphan) => serde_json::to_value(orphan).map(|orphan| ("orphan", orphan)),
            None => return Err(usage("<name>", ArgumentProblem::NotRecognised)),
        },
    };
    let (member, value) = found.map_err(|error| output_failed(&error))?;
    members.insert(member.to_owned(), value);
    let named = entry.and_then(pool_of_entry).into_iter().collect();
    pools::books_beside(client, &alias, root, &named, &mut members)
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        members,
        &Outcome::new(ReceiptCode::GoalViewCompleted),
    ))
}

/// POOL-VIEW (`runtime-client` 23): `pools <inst>`, `PoolView`: the application's pools as the
/// Runtime reads them now, beside the read's success code. Within the caller's budget the answer
/// is cut, its last pools first, and marked `pools_truncated` (`pools::within_budget`); it is never
/// exported. A refusal is the client's failure. Workflow #522 BOOK-B5-1 (`runtime-client` 39): with
/// what the application's resource book says, asked of a Runtime whose manifest declares it
/// (`pools::asks_book`, the install root of this program by its place).
fn pools_view(
    params: Params<'_>,
    client: &RuntimeClient,
    budget: Option<&Budget<'_>>,
) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let read = pools::read(client, &alias, crate::locate::program_root())
        .map_err(|error| client_failed(&error))?;
    let answer = pools::within_budget(&read, budget).map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        cli_line::members(answer, RESULT_MEMBER),
        &Outcome::new(ReceiptCode::PoolViewCompleted),
    ))
}

/// Workflow #515 FOCUS-READ (`runtime-client` 31): `foreground <inst>`, `ForegroundView`: the
/// resumed activity and each display's window focus as the Runtime reads them now, beside the
/// read's success code. The answer is a few displays and is never cut or exported. A refusal or a
/// failed read is the client's failure.
fn foreground_view(params: Params<'_>, client: &RuntimeClient) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let view = client
        .foreground_view(&alias)
        .map_err(|error| client_failed(&error))?;
    let answer = serde_json::to_value(&view).map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        cli_line::members(answer, RESULT_MEMBER),
        &Outcome::new(ReceiptCode::ForegroundViewCompleted),
    ))
}

/// Workflow #463 V3: which change `goals set` and `goals clear` send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GoalChange {
    Set,
    Clear,
}

/// Workflow #463 V3: `goals set <inst> <name> <value> [--expected-version]` and `goals clear <inst>
/// <name> [--expected-version]`, `EditGoal`: one value of the page set (the value as JSON) or
/// cleared, compared with the record's version when one is given (`0`: no record yet). The answer
/// is the edit (the record's version after it, the next `--expected-version`, and its event)
/// beside the edit's success code; a refusal is the refused receipt beside its outcome.
fn goals_edit(
    params: Params<'_>,
    client: &RuntimeClient,
    change: GoalChange,
) -> Result<Exit, Exit> {
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let name = required_text(params, "name")?.to_owned();
    let op = match change {
        GoalChange::Set => {
            let value = params
                .get("value")
                .ok_or_else(|| usage("<value>", ArgumentProblem::Required))?;
            actingcommand_contract::GoalEdit::Set {
                name,
                value_json: value.to_string(),
            }
        }
        GoalChange::Clear => actingcommand_contract::GoalEdit::Clear { name },
    };
    let expected_version = unsigned(params, "expected_version")?;
    let edited = match client.edit_goal(&alias, expected_version, op) {
        Ok(edited) => edited,
        Err(error) => return receipt_refused(error),
    };
    let members = serde_json::to_value(edited)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::success(
        members,
        &Outcome::new(ReceiptCode::EditGoalCompleted),
    ))
}

/// Workflow #429 R-8: the scope `pack-schedule set` names, one word: `instance:<inst>` (an alias,
/// an `instance_id` or an ADB port, resolved by one status read), `server:<server id>` or
/// `game:<game id>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleScope<'a> {
    Instance(&'a str),
    Server(&'a str),
    Game(&'a str),
}

/// Workflow #429 R-8: the scope word of `pack-schedule set`, the same from the command line's
/// words and from a `serve --stdio` line; another word, or one that names nothing after its kind,
/// is refused as `<scope>` `not_recognised`.
pub fn pack_schedule_scope(word: &str) -> Result<ScheduleScope<'_>, Exit> {
    let refused = || usage("<scope>", ArgumentProblem::NotRecognised);
    let (kind, name) = word.split_once(':').ok_or_else(refused)?;
    if name.is_empty() {
        return Err(refused());
    }
    match kind {
        "instance" => Ok(ScheduleScope::Instance(name)),
        "server" => Ok(ScheduleScope::Server(name)),
        "game" => Ok(ScheduleScope::Game(name)),
        _ => Err(refused()),
    }
}

/// Workflow #429 R-8: the rows `pack-schedule set` writes (`--rows`, a JSON list of
/// `{from_unix_ms, until_unix_ms?, schedulable}`; without `until_unix_ms` a row is open-ended); a
/// list of another shape is refused as `--rows` `wrong_type`. The Runtime checks the periods.
pub fn pack_schedule_rows(
    params: &Map<String, Value>,
) -> Result<Vec<actingcommand_contract::PackScheduleEditRow>, Exit> {
    let rows = Params::of(PACK_SCHEDULE_SET, params)
        .get("rows")
        .ok_or_else(|| usage("--rows", ArgumentProblem::Required))?;
    serde_json::from_value(rows.clone()).map_err(|_| usage("--rows", ArgumentProblem::WrongType))
}

/// `run start <inst> <package> [--recovery] [--deadline] [--wait]` (actingctl's `task-run`): the
/// package, and its recovery package, by their paths; with a wait, the run is prepared so that it
/// is named before its receipt, and a wait that ends first answers `command_wait_expired`.
fn run_start(params: Params<'_>, client: &RuntimeClient) -> Result<Exit, Exit> {
    let (alias, request) = run_start_request(params, client)?;
    let output = match duration(params, "wait")? {
        None => client
            .run_contained_task(&alias, request)
            .map_err(|error| client_failed(&error))?,
        Some(wait) => {
            let prepared = client
                .prepare_contained_task(&alias, request)
                .map_err(|error| client_failed(&error))?;
            let request_id = prepared.request_id();
            let correlation_id = prepared.correlation_id();
            let submitter = client.clone();
            match wait_at_most(wait, move || submitter.submit_prepared(prepared)) {
                Waited::Done(output) => output.map_err(|error| client_failed(&error))?,
                Waited::Expired => {
                    return Ok(expired(
                        ContractLocation::RunContainedTask,
                        wait,
                        Some(request_id),
                        Some(correlation_id),
                    ));
                }
            }
        }
    };
    run_start_answer(&output)
}

/// Workflow #463 S3-9: why one `--variable` is refused, as the one parser of `--variable`
/// ([`parse_variables`]) says it: the word of the vocabulary `argument_problem` and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableRefusal {
    pub problem: ArgumentProblem,
    pub message: String,
}

/// Workflow #463 S3-9 (`contracts/package-variables.md`, "Runs without a dispatch"): the
/// `--variable <name>=<json>` values `texts` of the command `command`, in the order given: the one
/// parser of `--variable`, which the scan replay, `standard-pack trial` and `run start` read with
/// (Workflow #463 V2 wrote it for the scan replay; S3-9 moved it here). A value given without its
/// value (blank, or the word `true` a flag without one leaves) is `value_missing`; one that is not
/// `<name>=<json>` (no `=`, an empty name, or a right side that is no JSON) `not_recognised`; a
/// name given twice `repeated`, never last-wins. What the name and the value may be is the
/// package's to judge.
pub fn parse_variables<'a>(
    command: &str,
    texts: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<(String, Value)>, VariableRefusal> {
    let mut given: Vec<(String, Value)> = Vec::new();
    for text in texts {
        if text == "true" || text.trim().is_empty() {
            return Err(VariableRefusal {
                problem: ArgumentProblem::ValueMissing,
                message: format!("{command} takes --variable <name>=<json>"),
            });
        }
        let Some((name, value)) = text.split_once('=').and_then(|(name, json)| {
            let value = serde_json::from_str::<Value>(json).ok()?;
            (!name.is_empty()).then_some((name, value))
        }) else {
            return Err(VariableRefusal {
                problem: ArgumentProblem::NotRecognised,
                message: format!("--variable {text} is not <name>=<json>"),
            });
        };
        if given.iter().any(|(given, _)| given == name) {
            return Err(VariableRefusal {
                problem: ArgumentProblem::Repeated,
                message: format!(
                    "{command} takes --variable {name} once; a repeated variable is refused, never \
                     last-wins"
                ),
            });
        }
        given.push((name.to_owned(), value));
    }
    Ok(given)
}

/// Workflow #463 S3-9: the values `run start`'s `--variable` gives, by name, read by
/// [`parse_variables`] before anything is sent; a refusal is `--variable` with its word. Fix round
/// 1: more values than a package can declare variables
/// ([`actingcommand_contract::MAX_PACKAGE_VARIABLES`]) are `--variable` `out_of_range`, the word
/// of a count out of its range, before anything is read.
fn run_variables(params: Params<'_>) -> Result<std::collections::BTreeMap<String, Value>, Exit> {
    let texts = list_of(params, "variable").unwrap_or_default();
    let given =
        parse_variables(RUN_START, texts.iter().map(String::as_str)).map_err(|refusal| {
            cli_line::failure(
                &cli_line::usage_invalid(Some("--variable"), refusal.problem),
                Some(refusal.message.as_str()),
            )
        })?;
    if given.len() > actingcommand_contract::MAX_PACKAGE_VARIABLES {
        let message = format!(
            "{RUN_START} takes at most {} --variable values, as many as a package can declare \
             variables; {} were given",
            actingcommand_contract::MAX_PACKAGE_VARIABLES,
            given.len()
        );
        return Err(cli_line::failure(
            &cli_line::usage_invalid(Some("--variable"), ArgumentProblem::OutOfRange),
            Some(message.as_str()),
        ));
    }
    Ok(given.into_iter().collect())
}

/// Workflow #482 T (`contracts/runtime-interface.md`, "The prerequisite paths of a contained
/// run"): the `(package_id, path)` words `run start`'s `--prerequisite <package_id>=<path>` gives,
/// in the order given, read before anything is sent, each refusal `--prerequisite` with its word:
/// a word without its value (blank, or the word `true` a flag without one leaves) is
/// `value_missing`; one that is not `<package_id>=<path>` (no `=`, an empty id or an empty path)
/// `not_recognised`; an id given twice `repeated`, never last-wins. Whether the run's chain
/// declares each id is the Runtime's to judge.
fn run_prerequisite_words(params: Params<'_>) -> Result<Vec<(String, String)>, Exit> {
    let refused = |problem: ArgumentProblem, message: String| {
        cli_line::failure(
            &cli_line::usage_invalid(Some("--prerequisite"), problem),
            Some(message.as_str()),
        )
    };
    let mut given: Vec<(String, String)> = Vec::new();
    for text in list_of(params, "prerequisite").unwrap_or_default() {
        if text == "true" || text.trim().is_empty() {
            return Err(refused(
                ArgumentProblem::ValueMissing,
                format!("{RUN_START} takes --prerequisite <package_id>=<path>"),
            ));
        }
        let Some((package_id, path)) = text
            .split_once('=')
            .filter(|(package_id, path)| !package_id.is_empty() && !path.is_empty())
        else {
            return Err(refused(
                ArgumentProblem::NotRecognised,
                format!("--prerequisite {text} is not <package_id>=<path>"),
            ));
        };
        if given.iter().any(|(given, _)| given == package_id) {
            return Err(refused(
                ArgumentProblem::Repeated,
                format!(
                    "{RUN_START} takes --prerequisite {package_id} once; a repeated prerequisite is \
                     refused, never last-wins"
                ),
            ));
        }
        given.push((package_id.to_owned(), path.to_owned()));
    }
    Ok(given)
}

/// Workflow #434 LAB-5G3: the instance `run start` names, resolved by one status read on
/// `client`, and the run's request: the package, and its recovery package, by their paths made
/// absolute, and the deadline (absent: the longest a run may have). `run start` reads them so
/// before it runs or prepares the run, as before. Workflow #463 S3-9: and the values its
/// `--variable` gives (`ContainedTaskRequest.variables`, `runtime-client` 11), read first: a
/// refused one reads nothing of the Runtime; without one the request is as before. Workflow #482
/// T: and the prerequisite paths its `--prerequisite` gives
/// (`ContainedTaskRequest.prerequisite_paths`, `runtime-client` 17), their words read first, each
/// path made absolute as the package's is; without one the request is as before.
fn run_start_request(
    params: Params<'_>,
    client: &RuntimeClient,
) -> Result<(String, ContainedTaskRequest), Exit> {
    let variables = run_variables(params)?;
    let prerequisite_words = run_prerequisite_words(params)?;
    let alias = alias_of(client, required_text(params, "instance")?)?;
    let package = canonical(required_text(params, "package")?)?;
    let recovery = match text(params, "recovery") {
        Some(path) => Some(canonical(path)?),
        None => None,
    };
    let mut prerequisites = Vec::with_capacity(prerequisite_words.len());
    for (package_id, path) in prerequisite_words {
        let path = canonical(&path)?;
        prerequisites.push(
            ContainedTaskPrerequisitePath::new(package_id, path.display().to_string())
                .map_err(|_| usage("--prerequisite", ArgumentProblem::Unusable))?,
        );
    }
    let deadline = match duration(params, "deadline")? {
        Some(deadline) => millis(deadline),
        None => ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS,
    };
    let request = ContainedTaskRequest::new(package.display().to_string())
        .and_then(|request| match recovery {
            Some(path) => request.with_recovery(ContainedTaskRecoveryBinding::new(
                path.display().to_string(),
            )?),
            None => Ok(request),
        })
        .and_then(|request| request.with_response_deadline_ms(deadline))
        .map_err(|_| usage("<package>", ArgumentProblem::Unusable))?;
    let request = if prerequisites.is_empty() {
        request
    } else {
        request
            .with_prerequisite_paths(prerequisites)
            .map_err(|_| usage("--prerequisite", ArgumentProblem::Unusable))?
    };
    if variables.is_empty() {
        return Ok((alias, request));
    }
    // A name outside a variable's form: the contract's own check of the request, before anything
    // is sent (fix round 1: too many values are refused `out_of_range` before, by
    // [`run_variables`]; the contract checks the count again).
    let request = request
        .with_variables(variables)
        .map_err(|_| usage("--variable", ArgumentProblem::NotRecognised))?;
    Ok((alias, request))
}

/// Workflow #434 LAB-5G3 (register §1.287, "Slice LAB-5G3"): `run start` for a front that answers
/// before the run's receipt, the MCP server's job: the run read as `run start` reads it and
/// prepared on `client`, so that it is named by its request id before anything of it is sent.
/// `client.submit_prepared` then submits it, and [`run_start_ended`] is the line of its end. The
/// row's `wait` is the front's to honour; it is not read here.
pub fn run_start_prepared(
    params: &Map<String, Value>,
    client: &RuntimeClient,
) -> Result<PreparedContainedTask, Exit> {
    let (alias, request) = run_start_request(Params::of(RUN_START, params), client)?;
    client
        .prepare_contained_task(&alias, request)
        .map_err(|error| client_failed(&error))
}

/// Workflow #434 LAB-5G3: the line of a prepared run's submission ([`run_start_prepared`]): the
/// line `run start` gives for its receipt, or the client's failure.
pub fn run_start_ended(submitted: Result<RuntimeFlowOutput, RuntimeClientError>) -> Exit {
    match submitted
        .map_err(|error| client_failed(&error))
        .and_then(|output| run_start_answer(&output))
    {
        Ok(exit) | Err(exit) => exit,
    }
}

/// The line of a run's receipt: `task_run_reported` beside it, or, for a run that ended failed and
/// still came back with its receipt, the receipt's own outcome on top, and the line exits
/// non-zero.
fn run_start_answer(output: &RuntimeFlowOutput) -> Result<Exit, Exit> {
    let completed = output.receipt().state() == RuntimeReceiptState::Completed;
    let outcome = if completed {
        Outcome::new(ActingctlCode::TaskRunReported)
    } else {
        output.receipt().outcome().clone()
    };
    let members = serde_json::to_value(output)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))?;
    Ok(cli_line::receipt(members, &outcome, !completed))
}

/// `run stop <id> [--cancel-only]` (MCP `ac_stop_run`): the run's cancellation, and without
/// `--cancel-only` the reset of its instance after it, waited for up to the longest run deadline.
fn run_stop(params: Params<'_>, client: &RuntimeClient) -> Result<Exit, Exit> {
    let id = required_text(params, "id")?;
    let request_id = serde_json::from_value::<RequestId>(Value::String(id.to_owned()))
        .map_err(|_| usage("<id>", ArgumentProblem::NotRecognised))?;
    if switch(params, "cancel_only") {
        let cancellation = client
            .cancel_contained_task(request_id)
            .map_err(|error| client_failed(&error))?;
        return Ok(completed(
            serde_json::to_value(&cancellation).map_err(|error| output_failed(&error))?,
        ));
    }
    let key =
        run_show::by_request_id(id).ok_or_else(|| usage("<id>", ArgumentProblem::NotRecognised))?;
    let run = run_show::read(client, key).map_err(|error| client_failed(&error))?;
    let status = client.status().map_err(|error| client_failed(&error))?;
    let alias = run
        .instance_id
        .and_then(|instance_id| {
            status
                .instances()
                .iter()
                .find(|instance| instance.instance_id() == instance_id)
                .map(|instance| instance.instance_alias().to_owned())
        })
        .ok_or_else(|| {
            cli_line::refused(
                &Outcome::new(ActingctlCode::RunUnknown).request_id(id),
                Some("the ledger names no configured instance for this run"),
            )
        })?;
    let wait = Duration::from_millis(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS);
    let stopped = client
        .cancel_contained_task_and_reset(&alias, request_id, wait)
        .map_err(|error| client_failed(&error))?;
    // MCP `ac_stop_run`'s answer: the cancellation and what became of the touch release.
    let mut answer = Map::new();
    answer.insert(
        "cancellation".to_owned(),
        serde_json::to_value(&stopped.status).map_err(|error| output_failed(&error))?,
    );
    match stopped.reset {
        Some(ContainedTaskResetOutcome::Done) => {
            answer.insert("touch_release".to_owned(), Value::from("done"));
        }
        Some(ContainedTaskResetOutcome::NotNeeded) => {
            answer.insert("touch_release".to_owned(), Value::from("not_needed"));
        }
        Some(ContainedTaskResetOutcome::Failed(error)) => {
            answer.insert("touch_release".to_owned(), Value::from("failed"));
            answer.insert(
                "touch_release_error".to_owned(),
                cli_line::outcome_value(
                    &error.outcome(),
                    cli_line::detail().unwrap_or(Detail::Full),
                ),
            );
        }
        None => {}
    }
    Ok(completed(Value::Object(answer)))
}

// ---- lines

/// A line `lab-ops` built; a dispatcher that did not take its first word is a defect of this
/// module, answered as an unknown word.
fn dispatched(exit: Option<Exit>) -> Exit {
    exit.unwrap_or_else(|| {
        cli_line::failure(
            &cli_line::usage_invalid(None, ArgumentProblem::Unknown),
            Some("the operation's command was not served"),
        )
    })
}

/// A typed result beside its success code.
fn reported(result: &impl Serialize, code: ActingctlCode) -> Exit {
    match serde_json::to_value(result) {
        Ok(value) => {
            cli_line::success(cli_line::members(value, RESULT_MEMBER), &Outcome::new(code))
        }
        Err(error) => output_failed(&error),
    }
}

/// #480 PG-2c: the `pause` row's answer, `runtime_scheduling_paused` beside the Runtime's result;
/// when the receipt's outcome carries a cause (a pause that stands and is not yet quiet,
/// `scheduling_pause_standing` with its stage and what is in the way, or one a shutdown or a
/// resume ended), that outcome as the line's cause, unchanged: facts only. Exit 0 either way.
/// Since 0.12.186: with `owner_epoch`, the epoch of the Runtime that answered, in which the
/// result's `revision` counts, so that the whole answer is what `resume`'s `expect` takes
/// (`scheduling::pause_expectation`).
fn reported_pause(
    paused: &actingcommand_runtime_client::SchedulingPauseAnswer,
    owner_epoch: OwnerEpoch,
) -> Result<Exit, Exit> {
    let mut members = result_members(&paused.result)?;
    members.insert(
        scheduling::PAUSE_OWNER_EPOCH.to_owned(),
        serde_json::to_value(owner_epoch).map_err(|error| output_failed(&error))?,
    );
    Ok(reported_with_cause(
        members,
        &paused.outcome,
        ActingctlCode::RuntimeSchedulingPaused,
    ))
}

/// The Runtime's `result` as the members of a line.
fn result_members(result: &RuntimeResult) -> Result<Map<String, Value>, Exit> {
    serde_json::to_value(result)
        .map(|value| cli_line::members(value, RESULT_MEMBER))
        .map_err(|error| output_failed(&error))
}

/// #480 PG-2c, and since #480 PG-2d the `resume` row's answer too: `code` beside the `members` of
/// the Runtime's result ([`result_members`]); when the completed receipt's `outcome` carries a
/// cause (`resume`, one of three: `scheduling_resume_without_reconnect`, a person's pause lifted
/// before it was quiet, with no reconnect; Workflow #479 F-2, `scheduling_resume_without_backend`,
/// an instance whose device system has no backend in this build, an iOS handset, resumed with no
/// reconnect attempted; or, RESUME-DEFER, `scheduling_resume_reconnect_deferred`, a member of a
/// device group resumed while another member held the device, its reconnect to follow once the
/// device is free), that outcome as the line's cause, unchanged: facts only. Decided by the
/// presence of a cause, never by its code. Exit 0 either way.
fn reported_with_cause(
    members: Map<String, Value>,
    outcome: &Outcome,
    code: ActingctlCode,
) -> Exit {
    let line = Outcome::new(code);
    let line = if outcome.causes().is_empty() {
        line
    } else {
        line.caused_by(outcome.clone())
    };
    cli_line::success(members, &line)
}

/// An answer of an operation whose only source was an MCP tool: `lab_operation_completed`
/// (Workflow #434 LAB-5G1b: this crate's code, whichever program serves the row).
fn completed(answer: Value) -> Exit {
    cli_line::success(
        cli_line::members(answer, RESULT_MEMBER),
        &Outcome::new(ActingctlCode::LabOperationCompleted),
    )
}

/// A result that does not encode: the developer line `actingctl_output_failed` alone, exit 1.
fn output_failed(error: &serde_json::Error) -> Exit {
    Exit {
        line: Err(format!("the JSON result cannot be encoded: {error}")),
        developer: None,
        code: 1,
    }
}

/// A Runtime client failure: its outcome (a refused receipt's outcome on top), non-zero.
fn client_failed(error: &RuntimeClientError) -> Exit {
    cli_line::refused(&error.outcome(), Some(&error.to_string()))
}

/// A refused write whose receipt the line prints: `{receipt}` beside the receipt's outcome;
/// without a receipt the client's failure.
fn receipt_refused(error: RuntimeClientError) -> Result<Exit, Exit> {
    let Some(receipt) = error.received_receipt() else {
        return Err(client_failed(&error));
    };
    let mut members = Map::new();
    members.insert(
        "receipt".to_owned(),
        serde_json::to_value(receipt).map_err(|encode| output_failed(&encode))?,
    );
    Ok(cli_line::receipt(members, &error.outcome(), true))
}

/// An instance selector that names no instance, or more than one.
fn selector_missed(miss: SelectorMiss, selector: &str) -> Exit {
    let text = match miss {
        SelectorMiss::Unknown => "the runtime status lists no instance with that alias",
        SelectorMiss::Ambiguous => {
            "more than one instance of the runtime status matches that selector"
        }
    };
    cli_line::refused(&miss.outcome(selector), Some(text))
}

/// A material read that answered nothing (MCP `ac_material`'s failures).
fn material_failed(failure: material::Failure) -> Exit {
    match failure {
        material::Failure::Usage(outcome)
        | material::Failure::NotText(outcome)
        | material::Failure::Unavailable(outcome) => cli_line::refused(&outcome, None),
        material::Failure::OutOfRange {
            argument,
            minimum,
            maximum,
        } => cli_line::failure(
            &cli_line::usage_invalid(Some(argument), ArgumentProblem::OutOfRange)
                .range_min(minimum)
                .range_max(maximum),
            None,
        ),
        material::Failure::Runtime(error) => client_failed(&error),
        material::Failure::RuntimeNoted { error, reached } => cli_line::refused(
            &error.outcome().caused_by(reached),
            Some(&error.to_string()),
        ),
    }
}

/// Workflow #434 LAB-5C: what one `material` line reads, decided in `served`, after the connection
/// is made, as the base checked `--max-bytes`' range there (fix 1: so `offset` or `max_bytes`
/// beside `out` is refused only once actingd answers the connection).
#[derive(Debug, PartialEq, Eq)]
pub enum MaterialRead<'a> {
    /// At most `max_bytes` of the material's text from `offset`: the row without `out`, as before.
    Text {
        reference: &'a str,
        offset: u64,
        max_bytes: u64,
    },
    /// The whole material, written into the directory `out` (MCP `ac_material`'s mode export).
    Whole { reference: &'a str, out: PathBuf },
}

/// Workflow #434 LAB-5C: the read `params` ask for. Without `out`, as before: the ref, the slice's
/// offset (0) and size (`material::DEFAULT_TEXT_BYTES`, from 1 to `material::MAX_TEXT_BYTES`).
/// With `out`, the whole material into that directory, made absolute; `offset` and `max_bytes`
/// belong to the slice and are refused beside it (`conflicting`), as MCP refuses them with its
/// mode export.
pub fn material_read(params: &Map<String, Value>) -> Result<MaterialRead<'_>, Exit> {
    let params = Params::of(MATERIAL, params);
    let reference = required_text(params, "ref")?;
    let Some(out) = text(params, "out") else {
        let offset = unsigned(params, "offset")?.unwrap_or(0);
        let max_bytes = unsigned(params, "max_bytes")?.unwrap_or(material::DEFAULT_TEXT_BYTES);
        if !(1..=material::MAX_TEXT_BYTES).contains(&max_bytes) {
            return Err(cli_line::failure(
                &cli_line::usage_invalid(Some("--max-bytes"), ArgumentProblem::OutOfRange)
                    .range_min(1_u64)
                    .range_max(material::MAX_TEXT_BYTES),
                None,
            ));
        }
        return Ok(MaterialRead::Text {
            reference,
            offset,
            max_bytes,
        });
    };
    if let Some(slice) = ["offset", "max_bytes"]
        .into_iter()
        .find(|name| params.contains_key(name))
    {
        return Err(usage(&flag_name(slice), ArgumentProblem::Conflicting));
    }
    let out = std::path::absolute(out).map_err(|_| usage("--out", ArgumentProblem::Unusable))?;
    Ok(MaterialRead::Whole { reference, out })
}

/// Workflow #434 LAB-5C: `material --out`: the whole material's `bytes`, whose `sha256` the read
/// verified, written into `out` as `<hex>.<extension>` by the writer MCP's exports share
/// (`material_export::write`); the line names the file, `{path, sha256, size}` beside
/// `lab_operation_completed`. A failed write is the writer's `material_export_failed`.
pub fn material_written(out: &Path, sha256: &str, extension: &str, bytes: &[u8]) -> Exit {
    match material_export::write(out, sha256, extension, bytes) {
        Ok(written) => completed(written),
        Err(failure) => cli_line::refused(&failure.outcome(), None),
    }
}

/// `facts` and `config`: the read's answer beside `code`. Workflow #434 LAB-5G1b: whole without a
/// budget, as before; with one, written whole through its export when it does not fit
/// (`facts::within_budget`), the line carrying the header and `answer_exported`. An answer that
/// could not be written is that write's failure. Workflow #503 FACT-P fix round 1: the read's own
/// warnings follow, exported or not (`facts::fitted_warnings`).
fn facts_line(
    client: &RuntimeClient,
    request: &facts::FactsRequest,
    code: ActingctlCode,
    budget: Option<&Budget<'_>>,
) -> Result<Exit, Exit> {
    let answered = facts::read(client, request).map_err(|failure| match failure {
        facts::Failure::Selector { miss, selector } => selector_missed(miss, &selector),
        facts::Failure::ConfigFactsMissing => cli_line::refused(
            &Outcome::new(ActingctlCode::ConfigFactsMissing),
            Some("the runtime fact snapshot holds no config.subsystems or no config.parameters.<section> record"),
        ),
        facts::Failure::Runtime(error) => client_failed(&error),
        facts::Failure::Output(error) => output_failed(&error),
    })?;
    Ok(match facts::within_budget(answered.answer, budget) {
        Ok(fitted) => {
            let (fitted, warnings) = facts::fitted_warnings(fitted, answered.warnings);
            let warnings = warnings.iter().map(cli_line::warning).collect();
            cli_line::success(
                budget::line_members(fitted, RESULT_MEMBER, warnings),
                &Outcome::new(code),
            )
        }
        Err(failure) => cli_line::refused(&failure, None),
    })
}

/// A wait that ended before its request did: `{request_id?, correlation_id?, state}` with
/// `command_wait_expired`, exit 1.
fn expired(
    operation: ContractLocation,
    wait: Duration,
    request_id: Option<RequestId>,
    correlation_id: Option<actingcommand_contract::CorrelationId>,
) -> Exit {
    let (members, outcome) = wait::expired(operation, wait, request_id, correlation_id);
    cli_line::receipt(members, &outcome, true)
}

// ---- the Runtime and the instance

/// A connection to the Runtime of `state_root` on the Lab channel, in the detail
/// `ACTINGCOMMAND_DETAIL` asks for (Workflow #434 LAB-5G1: as `connection` says: one made for this
/// call so, or the caller's kept one, whose detail is the caller's).
fn connect<'a>(state_root: &Path, connection: Connection<'a>) -> Result<Reached<'a>, Exit> {
    connection
        .reach(state_root, in_detail)
        .map_err(|error| client_failed(&error))
}

/// `config` in the detail `ACTINGCOMMAND_DETAIL` asks for.
fn in_detail(config: RuntimeClientConfig) -> RuntimeClientConfig {
    match cli_line::detail() {
        Ok(Detail::Codes) => config.with_detail(Detail::Codes),
        _ => config,
    }
}

/// Since 0.12.197: one more connection to the Runtime of `state_root`, of its own, for a read after a
/// request that failed on the call's (`takeover::hand_back`), which that failure may have ended: made as
/// the call's was, or, for a call on a connection its caller keeps, as the program in force connects.
fn connect_again(
    state_root: &Path,
    connection: Connection<'_>,
) -> Result<RuntimeClient, RuntimeClientError> {
    let own = match connection {
        Connection::Connect(_) => connection,
        Connection::Kept(_) => Connection::per_call(),
    };
    own.reach(state_root, in_detail).map(Reached::into_client)
}

/// Since 0.12.205: the connection of a device window ([`connect_again`]), which the window alone uses
/// (`contracts/live-view.md`, "Window control"): the Runtime ends a window with its connection, and a
/// receipt lost on it ends every further use of it.
fn own_connection(state_root: &Path, connection: Connection<'_>) -> Result<RuntimeClient, Exit> {
    connect_again(state_root, connection).map_err(|error| client_failed(&error))
}

/// The alias of the instance `selector` names (alias, `instance_id` or ADB port), after one
/// status read.
fn alias_of(client: &RuntimeClient, selector: &str) -> Result<String, Exit> {
    let status = client.status().map_err(|error| client_failed(&error))?;
    instance_selector::select(status.instances(), selector)
        .map(|instance| instance.instance_alias().to_owned())
        .map_err(|miss| selector_missed(miss, selector))
}

/// The alias of the optional `instance` parameter.
fn optional_alias(client: &RuntimeClient, params: Params<'_>) -> Result<Option<String>, Exit> {
    match text(params, "instance") {
        Some(selector) => alias_of(client, selector).map(Some),
        None => Ok(None),
    }
}

/// A package path as the Runtime opens it.
fn canonical(path: &str) -> Result<PathBuf, Exit> {
    std::fs::canonicalize(path).map_err(|error| {
        cli_line::refused(
            &Outcome::new(ActingctlCode::ActingctlPackageResolutionFailed)
                .path(path)
                .caused_by(Outcome::from_io_error(
                    &error,
                    actingcommand_contract::outcome::IoOp::Canonicalize,
                )),
            Some("the contained task package cannot be resolved"),
        )
    })
}

// ---- parameters

// Workflow #434 LAB-5B1: each reads by name through the row's constant ([`Params`]).

fn text<'a>(params: Params<'a>, name: &str) -> Option<&'a str> {
    params.get(name).and_then(Value::as_str)
}

fn required_text<'a>(params: Params<'a>, name: &str) -> Result<&'a str, Exit> {
    text(params, name).ok_or_else(|| usage(&format!("<{name}>"), ArgumentProblem::Required))
}

fn switch(params: Params<'_>, name: &str) -> bool {
    params.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn unsigned(params: Params<'_>, name: &str) -> Result<Option<u64>, Exit> {
    match params.get(name) {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| usage(&flag_name(name), ArgumentProblem::WrongType)),
    }
}

/// A `list<string>`, `key` or `key_value` parameter: its strings.
fn list_of(params: Params<'_>, name: &str) -> Option<Vec<String>> {
    match params.get(name)? {
        Value::Array(items) => Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        ),
        Value::String(item) => Some(vec![item.clone()]),
        _ => None,
    }
}

fn duration(params: Params<'_>, name: &str) -> Result<Option<Duration>, Exit> {
    match params.get(name) {
        None => Ok(None),
        Some(Value::String(text)) => parse_duration(text)
            .map(Some)
            .ok_or_else(|| usage(&flag_name(name), ArgumentProblem::WrongType)),
        Some(_) => Err(usage(&flag_name(name), ArgumentProblem::WrongType)),
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn flag_name(name: &str) -> String {
    format!("--{}", name.replace('_', "-"))
}

fn usage(argument: &str, problem: ArgumentProblem) -> Exit {
    cli_line::failure(&cli_line::usage_invalid(Some(argument), problem), None)
}

/// actingctl's words for a command LAB-1 moved, built from the operation's parameters.
struct Argv(Vec<OsString>);

impl Argv {
    fn new(words: &[&str]) -> Self {
        Self(words.iter().map(OsString::from).collect())
    }

    fn word(&mut self, word: impl Into<OsString>) {
        self.0.push(word.into());
    }

    fn flag(&mut self, flag: &str, value: impl Into<OsString>) {
        self.0.push(OsString::from(flag));
        self.0.push(value.into());
    }

    fn state_root(&mut self, state_root: &Path) {
        self.flag(core_reads::STATE_ROOT_FLAG, state_root);
    }

    /// Workflow #434 LAB-5B1: the parameter `name`, when given, as its row's constant writes it.
    /// Before the slice each row's arm wrote its parameters itself, in the same order and forms
    /// (Workflow #434 LAB-5A's `options_of` the `Written::Each` ones, in the row's order).
    fn param(&mut self, params: Params<'_>, name: &str, written: Written) -> Result<(), Exit> {
        match written {
            Written::Word => self.word_of(params, name),
            Written::Flag(flag) => self.flag_of(params, name, flag),
            Written::Switch(flag) => self.switch_of(params, name, flag),
            Written::Joined(flag) => {
                if let Some(items) = list_of(params, name) {
                    self.flag(flag, items.join(","));
                }
            }
            Written::Each(flag) => {
                if let Some(value) = params.get(name) {
                    self.written(flag, value);
                }
            }
            Written::SinceNow(flag) => self.since(params, name, flag)?,
            Written::RunOrRequest(run_flag, request_flag) => {
                if let Some(id) = text(params, name) {
                    let flag = if run_show::by_request_id(id).is_none()
                        && run_show::by_run_id(id).is_some()
                    {
                        run_flag
                    } else {
                        request_flag
                    };
                    self.flag(flag, id);
                }
            }
            // Read where it goes, beside the words (`dispatched_with_state_root`).
            Written::Beside => {}
        }
        Ok(())
    }

    /// The parameter `name` as a word, when given.
    fn word_of(&mut self, params: Params<'_>, name: &str) {
        if let Some(value) = params.get(name) {
            self.word(scalar(value));
        }
    }

    /// The parameter `name` as `flag <value>`, when given.
    fn flag_of(&mut self, params: Params<'_>, name: &str, flag: &str) {
        if let Some(value) = params.get(name) {
            self.flag(flag, scalar(value));
        }
    }

    /// The switch `name` as `flag`, when set.
    fn switch_of(&mut self, params: Params<'_>, name: &str, flag: &str) {
        if switch(params, name) {
            self.word(flag);
        }
    }

    /// `flag` (`--since-unix-ms`): now less the duration of the parameter `name` (`since`).
    fn since(&mut self, params: Params<'_>, name: &str, flag: &str) -> Result<(), Exit> {
        let Some(since) = duration(params, name)? else {
            return Ok(());
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| cli_line::refused(&Outcome::new(ActingctlCode::ClockUnavailable), None))?;
        let since = now.saturating_sub(since);
        self.flag(flag, millis(since).to_string());
        Ok(())
    }

    /// Workflow #434 LAB-5A fix 1: the members the row does not declare, which only the command
    /// line hands on (`words::KEPT_FLAGS`; `devices bind --root` until #398 DB-2 fix round 1
    /// declared it), each under the flag of its name, as the row's further flags went before
    /// LAB-5A.
    fn further(&mut self, operation: &Operation, params: &Map<String, Value>) {
        for (name, value) in further_flags(operation, params) {
            self.written(&flag_name(name), value);
        }
    }

    /// `flag` with `value`: `true` the flag alone, `false` nothing, a list item by item, another
    /// value the flag and the value.
    fn written(&mut self, flag: &str, value: &Value) {
        let items = match value {
            Value::Array(items) => items.as_slice(),
            other => std::slice::from_ref(other),
        };
        for item in items {
            match item {
                Value::Bool(true) => self.word(flag),
                Value::Bool(false) => {}
                other => self.flag(flag, scalar(other)),
            }
        }
    }
}

/// A parameter's value as one command-line word.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

// ---- moved with this module from actinglab's words (`apps/actinglab/src/cli_module/words.rs`),
// which reads them from here

/// The member that held the further words of the rows whose command line handed them on to a
/// command that ignored them (actinglab's `LENIENT_ON_COMMAND_LINE`, gone with Workflow #434
/// LAB-5B4); no row declares it and no command line writes it now, and a call that carries it is
/// refused by name (`serve --stdio` refuses it as undeclared).
pub const MORE_WORDS: &str = "words";

/// The members of `params` the row does not declare: on the command line, the global options and
/// the undeclared flags of actinglab's `KEPT_FLAGS` handed on (never [`MORE_WORDS`]), in the map's
/// order.
pub fn further_flags<'a>(
    operation: &Operation,
    params: &'a Map<String, Value>,
) -> Vec<(&'a str, &'a Value)> {
    params
        .iter()
        .filter(|(name, _)| {
            name.as_str() != MORE_WORDS
                && !operation.params.iter().any(|param| &param.name == *name)
        })
        .map(|(name, value)| (name.as_str(), value))
        .collect()
}

/// A duration as the table writes it: a whole number with `ms`, `s`, `m` or `h`.
pub fn parse_duration(text: &str) -> Option<Duration> {
    let (number, unit) = text
        .find(|character: char| !character.is_ascii_digit())
        .map(|split| text.split_at(split))?;
    let number = number.parse::<u64>().ok()?;
    match unit {
        "ms" => Some(Duration::from_millis(number)),
        "s" => Some(Duration::from_secs(number)),
        "m" => number.checked_mul(60).map(Duration::from_secs),
        "h" => number.checked_mul(3600).map(Duration::from_secs),
        _ => None,
    }
}
