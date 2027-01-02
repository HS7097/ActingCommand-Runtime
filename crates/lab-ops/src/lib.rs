// SPDX-License-Identifier: AGPL-3.0-only

//! The Lab's operation layer (Workflow #434 LAB-1; `contracts/lab-two-entries.md` §4, §8 and
//! §9; register §1.287).
//!
//! - [`table`]: the operation table `contracts/lab-operations.json` read into typed rows, the
//!   one source of the Lab's operations (contract §9.1).
//! - [`initiator`]: the six words that say where a request or an operation came from (§4.1).
//! - [`locate`]: the default location of an installed Lab program, its root and its state root,
//!   with no `--root` and no `--state-root` (§9.3).
//! - actingctl's read and write modules (register §1.287, LAB-1 row) and the helpers they
//!   share, moved here unchanged: actingctl calls them from this crate and answers as before
//!   (same words, output, codes and exit codes) until LAB-7 deletes it. Their texts still say
//!   `actingctl`, the program that runs them. `codes` stays the registry of the catalog owner
//!   `actingctl` (`contracts/outcome-codes/actingctl.json`), whose crate this now is.
//! - Workflow #434 LAB-1b: the other 23 core operations, whose code was in actingctl's `main.rs`
//!   and in MCP's tools (register §1.287, LAB-1b row): a function per operation that sends its
//!   requests on a connection it is given (for `app`, through the actinglab child it runs) and
//!   shapes its answer, which actingctl's CLI and MCP server call and wrap as before; [`served`]
//!   names the function that serves each core operation of LAB-1 and LAB-1b.
//! - Workflow #434 LAB-5D: [`budget`], the answer budget. It is the caller's: the reads whose MCP
//!   answers were cut or exported in MCP's own code (`status`, `diagnose`, `events`, `schedule`,
//!   `runs`, `run evidence`, `codes`; `facts`, `packs`, `remedy`, `summary`) do it here, each in
//!   its module's `within_budget`, only when the caller passes a budget.
//! - Workflow #434 LAB-5G1: [`core_ops`], the code that serves each row actinglab's CLI module
//!   served itself, from the row and its parameters, moved from actinglab.

#![forbid(unsafe_code)]

// Workflow #378 A5: the one result line of every exit; Workflow #434 LAB-2: built and returned
// here, printed by the program.
pub mod cli_line;
// Workflow #389 MCP-14: `codes` (MCP `ac_outcome_code`), entries of the embedded outcome catalog.
pub mod code_lookup;
// actingctl's outcome codes (Workflow #378 A2a).
pub mod codes;
pub mod events;
// Workflow #389 MCP-4: `facts --program | --instance` and `status --config` (MCP `ac_facts`).
pub mod facts;
pub mod packs;

// Workflow #389 MCP-5a: `observe --export` (MCP `ac_observe`), with the instance selector and the
// material export writer it shares with MCP.
pub mod instance_selector;
pub mod material_export;
pub mod observe_export;

// Workflow #389 MCP-3: `runs` (MCP `ac_runs`); it uses MCP-5a's instance selector above.
pub mod run_list;
// Workflow #468 S5: how `runs`, `diagnose` and `report export` ask the Runtime's run index.
mod run_index;

// Workflow #389 MCP-7: `diagnose` (MCP `ac_diagnose`), with the child-process runner it shares
// with MCP for `actingd suspended`.
pub mod child;
pub mod diagnose;

// Workflow #389 MCP-8: `overview` (MCP `ac_overview`), with the read both share.
pub mod overview;

// Workflow #389 MCP-6: `run evidence` (MCP `ac_run_evidence`).
pub mod run_evidence;

// Workflow #398 RD-1c: `devices list|bind|unbind` (MCP `ac_devices`, `ac_device_bind`,
// `ac_device_unbind`).
pub mod devices;
// Workflow #513 hot slice 6 (since 0.12.200): what the Runtime that runs does of a binding `devices
// bind` or `devices unbind` wrote.
mod binding_apply;

// Workflow #410 item 6: `capability-gap` (MCP `ac_capability_gap`), the local capability-gap log.
pub mod capability_gap;

// Workflow #411 B15 R6: `remedy set|get|lift` (MCP `ac_remedy_set`, `ac_remedy_get`), an
// instance's remedy choices.
pub mod remedy;

// #422 LN-7c C: `evidence mark-seen` (MCP `ac_evidence_mark_seen`), the confirmation that an
// evidence frame or a run was seen, by which the next cleaning may delete it. It reads nothing.
pub mod evidence_read;

// Workflow #386 SR-6b, MCP-19b: `schedule` (MCP `ac_schedule`), the latest policy evaluation's
// explanation, and what `overview` and `diagnose` show of it.
pub mod schedule;

// Workflow #429 R-2: `perf-preset set|get` (MCP `ac_perf_preset`), the performance presets.
pub mod perf_preset;

// Workflow #429 R-12: `routine-summary` (MCP `ac_routine_summary`), the routine summary's health
// statistics.
pub mod routine_summary;

// Workflow #434 LAB-1: the operation table, the initiator and the default location.
pub mod initiator;
pub mod locate;
pub mod table;

// Workflow #434 LAB-1b: the other core operations (register §1.287, LAB-1b row), by group of the
// table: runs and materials (`run show`, `material`, `targets`, `targets set`, `frames`),
// scheduling (`pause`, `resume`, `offset`), configuration and monitors (`config set`, `config
// clear`, `monitor set`, `monitor clear`), facts (`facts publish`), emulators (`discover`, `emu
// start|stop|restart|selfcheck`), games (`app launch|restart|stop`) and the rest (`shutdown`,
// `wake-test`); with the bounded wait of `emu start|stop|restart`, and the shutdown wait and the
// process probe it reads, moved from actingctl unchanged; and `lab_child`, actinglab run as a
// child and its envelope read, which `app` runs and MCP's other Lab tools share.
pub mod apps;
pub mod configure;
pub mod emulators;
pub mod fact_publish;
pub mod frames;
pub mod lab_child;
pub mod material;
pub mod process_probe;
pub mod run_show;
pub mod scheduling;
pub mod shutdown;
pub mod shutdown_wait;
pub mod targets;
pub mod wait;
pub mod wake_test;

// Workflow #434 LAB-1b: the registry of the core operations this crate serves.
pub mod served;

// Workflow #434 LAB-2: the program whose command lines the moved commands serve (actingctl's CLI
// channel, or actinglab's Lab channel), and `drill` (actingctl's `ladder-drill`, MCP
// `ac_ladder_drill`), moved from actingctl so that actinglab's CLI module serves it too.
pub mod front;
pub mod ladder_drill;

// Workflow #434 LAB-5D: the answer budget, the caller's: what it passes to say that an answer
// must fit and where one that does not is written whole; the reads that cut or export take it.
pub mod budget;

// Workflow #434 LAB-5G1: the code that serves the rows actinglab's CLI module served itself (the
// core rows but `app launch|restart|stop`, and `run start`, `run stop`, `reset`, `drill`), moved
// from actinglab so that another program serves them with it; the program gives what stays its
// own (`core_ops::Caller`).
pub mod core_ops;

// Workflow #434 LAB-5B1: the parameters the code of each row `core_ops` serves reads, one constant
// per row, which that code reads them through and builds a row's command line from.
pub mod core_reads;

// Workflow #467 RPT-1: `report export`, one problem report archive of the errors view (the newest
// failed and unfinished runs, the ledger's errors view, the versions), which `core_ops` serves.
pub mod report;

// Workflow #482 6a: the readings an ended run left unresolved, from its task diagnostic stream, as
// `run show` and actinglab's `standard-pack trial` answer them (K1-V: and what its steps passed
// over).
pub mod unresolved_readings;

// POOL-VIEW (`runtime-client` 23): `pools`, one application's pools read now, cut to a caller's
// budget and never written to a file.
pub mod pools;

// FACT-PREFIX (`runtime-client` 27): the Lab's reads of the Runtime's own facts by key prefix, kept
// by a Runtime whose manifest declares it and read whole otherwise.
pub mod runtime_facts;

// #517 TAKEOVER (0.12.170): `takeover` and `handback`, an agent's hold of every application of a
// device that the Runtime lifts by itself at its deadline, and its release, which `core_ops`
// serves. Realtime S4 (0.12.182): the takeover's mode, declared at the takeover and switched by
// `takeover mode`.
pub mod takeover;

// A pause lifted by hand (0.12.183; `runtime-client` 36): `task lift`, a person's lift of the pause
// that holds a pair, asked only of a Runtime that serves it, which `core_ops` serves.
pub mod task_lift;

// Workflow #285 (since 0.12.206; `runtime-client` 56): the rows `ledger hold list|add|release|export|
// import`, what of the ledger and its files a person marked to be left, which `core_ops` serves.
pub mod ledger_hold;

// Workflow #285 R9a (since 0.12.206; `runtime-client` 58): what was reclaimed of a run's records, which
// `runs`, `run show` and `run evidence` put beside what they read of it.
pub mod reclaimed;

// The console's live view, the Lab's probe (since 0.12.183; the coordinator's rulings of 12-20 on
// the probe): `live-view probe`, one view of a device opened, its surface read for some seconds and
// the view closed, answered in numbers and words only, which `core_ops` serves.
pub mod live_view_probe;

// Workflow #526 standby (since 0.12.193): `standby`, `standby set` and `standby clear`, the package
// an idle application rests by, which `core_ops` serves; the packages it may name are listed by the
// program's package reader. Since 0.12.200 `standby packages`: those of one game root, without a
// Runtime. Since 0.12.205 `standby here set` and `standby here clear`: the application a device that
// several share rests on.
pub mod standby;

// Test-only: Workflow #434 LAB-1, the slice's named tests (`lab_ops_table_complete`,
// `lab_ops_locate_defaults`).
#[cfg(test)]
mod gate_434_lab1;
// Test-only: Workflow #434 LAB-1b, the slice's named test (`lab_ops_core_rows_served_by_lab_ops`).
#[cfg(test)]
mod gate_434_lab1b;
// Test-only: Workflow #434 LAB-5D, the slice's named tests (`lab_ops_no_budget_whole_answer`,
// `lab_ops_budget_cuts_keep_their_markers`, `lab_ops_budget_exports_the_header`).
#[cfg(test)]
mod gate_434_lab5d;
// Test-only: Workflow #434 LAB-5G1b, the slice's named test of the table
// (`lab_ops_undeclared_members_follow_the_table`).
#[cfg(test)]
mod gate_434_lab5g1b;
// Test-only: Workflow #434 LAB-5B1, the slice's named tests of the core rows' constants
// (`core_reads`): each held equal to its row, the command lines held to their parsers.
#[cfg(test)]
mod gate_434_lab5b1;
// Test-only: the coordinator's rulings of 12-20 on the kept session, item 8 (0.12.183): actinglab's
// `frame --out <file>` writes that file; `observe --export <dir>` and MCP's directory as before.
#[cfg(test)]
mod gate_frame_out;
// Test-only: Workflow #438 HELD-1, the diagnose half of `held_t9` (the instance's held rows and
// the mark on its `not_run` rows).
#[cfg(test)]
mod gate_438_held;
// Test-only: Workflow #434 LAB-6S1a, the six initiator words this crate writes are the contract
// crate's (`lab_ops_initiator_words_are_the_contracts`).
#[cfg(test)]
mod gate_434_lab6s1a;
// Test-only: Workflow #434 LAB-6S3, the contract crate's UI list is the table's `ui_kinds`
// (`lab_ops_ui_allows_is_the_tables_ui_kinds`).
#[cfg(test)]
mod gate_434_lab6s3;
// Test-only: the console's live view, S0, the table's rows of the four requests of a view (on the
// UI list; since the probe, sent by its row alone and out of `not_exposed`).
#[cfg(test)]
mod gate_live_view_s0;
// Test-only: the console's live view, the Lab's probe: `live-view probe` on a scripted Runtime and
// a surface written in this process, its clock the test's.
#[cfg(all(test, windows))]
mod gate_live_view_probe;
// Test-only: Workflow #467 RPT-1, the slice's named tests of `report export` (the summary from
// made-up evidence, the stream filter, the frames, the output's refusals, the secrets and masks,
// the reads, no frames, the size bound, the errors view and the table's row).
#[cfg(test)]
mod gate_467_rpt1;
// Test-only: #463 S1-3, `apps::App` passes `--record` and the waits of the screen after the
// operation (`s13_the_app_line_carries_record_and_its_waits_when_asked`).
#[cfg(test)]
mod gate_463_s13;
// Test-only: #398 DB-2, `devices` before an installation is selected, the device key, the bind by
// key and the rows a bind refuses (register §1.467).
#[cfg(test)]
mod gate_398_db2;
// Test-only: Workflow #479 F-2, `devices` lists and binds an iOS handset's phone through a
// scripted `acib` (register §1.482).
#[cfg(test)]
mod gate_479_f2;
// Test-only: Workflow #479 G1, `devices` binds one device to the members of one device group and
// lists every alias of it; the private file's reader takes a device bound twice.
#[cfg(test)]
mod gate_479_g1;
// Test-only: Workflow #513 hot slice 6: `devices bind` and `devices unbind` taken in use by the
// Runtime that runs.
#[cfg(test)]
mod gate_513_hot6;
// Test-only: the adb gate, S0, the adb server a `devices` call asks and what its adb is started
// with.
#[cfg(test)]
mod gate_adb_port;
// Test-only: #480 PG-2e, an overview row passes the instance pause's mode and what is in its way
// through; the `status` and `pause` rows keep their parameters (register §1.485).
#[cfg(test)]
mod gate_480_pg2e;
// Test-only: Workflow #482 6a, a run's unresolved readings in the answers of `run show` and
// `standard-pack trial`, and an answer without one unchanged.
#[cfg(test)]
mod gate_482_6a;
// Test-only: Workflow #482 K1-V, what a run's steps passed over in the answers of `run show` and
// `standard-pack trial`, and an answer whose steps passed over nothing unchanged.
#[cfg(test)]
mod gate_482_k1v;
// Test-only: POOL-VIEW, the answer of `pools` is the view, cut to a budget and marked, and never
// written to a file.
#[cfg(test)]
mod gate_pool_view;
// Test-only: Workflow #434 LAB-7, what actingctl's retired gates held of the request a core row
// sends (the pause's bounds and empty instance, run start's deadline and recovery package).
#[cfg(test)]
mod gate_434_lab7;
// Test-only: Workflow #526 rest here (0.12.205), the application a shared device rests on named,
// moved and cleared by the core rows over real settings behind a scripted Runtime, and a move that
// fails on its way.
#[cfg(test)]
mod gate_526_standby_here;
// Test-only: Workflow #501 L-1 (ledger revision 14), the tags of a run's external steps in the
// answers of `runs`, `run show` and `run evidence`, and a native run's answers unchanged.
#[cfg(test)]
mod gate_501_l1;
// Test-only: Workflow #285 R9a, what the Lab asks of the reclaiming of a run's records: of which
// Runtime, and what an answer that fails leaves in the run's answer.
#[cfg(test)]
mod gate_285_r9a;
// Test-only: since 0.12.200, an A/B installation, by the place of a program or by a root given, is
// refused as the installer refuses it, never read as a single-location root or as no root.
#[cfg(test)]
mod gate_retire_ab_slots;
// Test-only: since 0.12.205, who is paused in a diagnosis is the running Runtime's answer and the
// `actingd suspended` child its detail: a late child, one in time, a Runtime that refuses or does
// not know the request, and a diagnosis that fails.
#[cfg(test)]
mod gate_diagnose_core;
// Test-only: ROUT-L RL-1c (#411), the standard-pack game root fixtures of `packs::tests`.
#[cfg(test)]
#[path = "../../../tests/support/standard_pack_schedule.rs"]
mod standard_pack_schedule_fixture;

use actingcommand_contract::SanitizationError;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{Category, IoOp, Outcome, RawSource};
use std::fmt;
use std::io::{self, Read};
use std::path::Path;

/// Workflow #382 A1-FLAG: the flags a subcommand of this crate takes (`devices`, `remedy`,
/// `evidence`, `perf-preset` and `run` by their action), as its usage lists them; `None` for a
/// word that is no such subcommand. Any other flag, a flag given twice and a word that is no flag
/// are refused by name (Fail Loud: nothing is ignored silently). Workflow #434 LAB-1: these are
/// the arms of actingctl's `flags_of` for the commands whose modules moved here, unchanged;
/// actingctl's own table asks this one for every other word.
pub fn flags_of(command: &str, action: Option<&str>) -> Option<&'static [&'static str]> {
    let flags: &'static [&'static str] = match command {
        // Workflow #389 MCP-14: the list flags of `codes`; its code is a positional word.
        "codes" => &["--prefix", "--owner", "--limit", "--cursor"],
        // Workflow #389 MCP-1: `events`, one flag per parameter of `ac_events`
        // (`events::PARAMETERS`); MCP-2 adds `--event-types` and `--fact-key`, Workflow #512
        // `--task-prefix`.
        "events" => &[
            "--state-root",
            "--instance",
            "--view",
            "--since-unix-ms",
            "--until-unix-ms",
            "--after-sequence",
            "--through-sequence",
            "--event-type",
            "--event-types",
            "--exclude-event-types",
            "--fact-key",
            "--min-severity",
            "--max-severity",
            "--origin-module",
            "--task-id",
            "--run-id",
            "--request-id",
            "--correlation-id",
            "--task-prefix",
            "--detail",
            "--limit",
            "--cursor",
            "--wait-s",
        ],
        // Workflow #389 MCP-6: `run evidence`, by request_id or run_id, a page of steps.
        "run" if action == Some(run_evidence::ACTION) => &[
            "--state-root",
            "--request-id",
            "--run-id",
            "--from-step",
            "--limit",
            // #411 A42: whole steps or step summaries.
            "--detail",
        ],
        // Workflow #398 RD-1c: `devices`; the alias and the handle are positional words.
        // #398 DB-2: `list` also takes a candidate configuration, or neither it nor a state root,
        // and the caller's salt, as text or from a variable.
        "devices" if action == Some(devices::LIST) => &[
            "--state-root",
            "--root",
            devices::CONFIG_FLAG,
            devices::KEY_SALT_FLAG,
            devices::KEY_SALT_ENV_FLAG,
            devices::WITH_RUNTIME_FLAG,
            devices::BINDING_TICKET_FLAG,
            devices::GROUP_BINDING_TICKET_FLAG,
        ],
        // #398 DB-1: `bind` also takes a candidate configuration in place of `--state-root`, and
        // the channel `ui`; #398 DB-2: the device key in place of its handle, and the salt.
        "devices" if action == Some(devices::BIND) => &[
            "--state-root",
            "--root",
            devices::CONFIG_FLAG,
            devices::BOUND_VIA_FLAG,
            devices::DEVICE_KEY_FLAG,
            devices::KEY_SALT_FLAG,
            devices::KEY_SALT_ENV_FLAG,
        ],
        // Workflow #513 hot slice 6: `--root`, the module's own, whose configuration says which
        // applications one phone has; no word of the row's usage.
        "devices" if action == Some(devices::UNBIND) => &["--state-root", "--root"],
        // Workflow #410 item 6: both texts are required; no root is read.
        capability_gap::COMMAND => &["--capability", "--why"],
        // Workflow #411 B15 R6: `remedy set` writes one scope's rows, an instance's or a game's
        // (no `--server`: a server id is not game-qualified); `get` and `lift` take one instance.
        remedy::COMMAND if action == Some(remedy::SET) => {
            &["--state-root", "--instance", "--game", "--rows"]
        }
        remedy::COMMAND if matches!(action, Some(remedy::GET | remedy::LIFT)) => {
            &["--state-root", "--instance"]
        }
        // #422 LN-7c C: a confirmation names one frame (`--artifact`) or one run (`--run`).
        evidence_read::COMMAND if action == Some(evidence_read::MARK_SEEN) => {
            &["--state-root", "--artifact", "--run"]
        }
        // Workflow #429 R-2: `set` names its preset as a word; both read the Runtime's facts.
        perf_preset::COMMAND if matches!(action, Some(perf_preset::SET | perf_preset::GET)) => {
            &["--state-root"]
        }
        // Workflow #429 R-12: one width flag (no value), the instance and the cursor.
        routine_summary::COMMAND => &[
            "--state-root",
            routine_summary::HOUR,
            routine_summary::DAY,
            "--instance",
            routine_summary::SINCE,
        ],
        _ => return None,
    };
    Some(flags)
}

/// Reads at most `limit` bytes of an input file; a longer file is `TooLarge`.
pub fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, InputProblem> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|error| InputProblem::Io(error, IoOp::Open))?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| InputProblem::Io(error, IoOp::Read))?;
    if bytes.len() > limit {
        return Err(InputProblem::TooLarge(limit));
    }
    Ok(bytes)
}

/// Why a subcommand's bounded input file (`--record-file`, `--policy-file`, `--rows`) cannot be
/// used.
#[derive(Debug)]
pub enum InputProblem {
    /// Opening (`IoOp::Open`) or reading (`IoOp::Read`) it failed.
    Io(io::Error, IoOp),
    /// It holds no byte.
    Empty,
    /// It is larger than its bound, in bytes.
    TooLarge(usize),
    /// Its text is not UTF-8.
    NotUtf8(std::string::FromUtf8Error),
    /// Its JSON does not decode.
    Json(serde_json::Error),
    /// The contract refuses its content.
    Invalid(SanitizationError),
}

impl InputProblem {
    /// `top` with what this problem adds: the I/O or decode failure as its `caused_by` link
    /// (`foreign_os_error`, `foreign_data_error`), the size, or the contract's refusal code.
    pub fn attach(&self, top: Outcome) -> Outcome {
        match self {
            Self::Io(error, op) => top.caused_by(Outcome::from_io_error(error, *op)),
            Self::Empty => top.actual_bytes(0_u64),
            Self::TooLarge(limit) => top.limit_bytes(*limit),
            Self::NotUtf8(error) => top.caused_by(foreign_data_error(error)),
            Self::Json(error) => top.caused_by(foreign_data_error(error)),
            Self::Invalid(error) => top.caused_by(Outcome::new(error.code())),
        }
    }
}

/// `foreign_data_error` for JSON text a decoder refused: the decoder's message verbatim as
/// `raw_text` (spec §7).
pub fn foreign_data_error(error: &impl fmt::Display) -> Outcome {
    Outcome::new(ContractCode::ForeignDataError)
        .raw_source(RawSource::Json)
        .raw_text(error.to_string())
}

/// `top` caused by `cause`. A fatal cause is the top itself: a fatal link needs a fatal top
/// (spec §5), and the operation ended in that condition. Workflow #434 LAB-1b: moved from
/// actingctl's `main.rs` (where `install-transition` read it too until Workflow #434 LAB-6S4a).
pub fn with_cause(top: Outcome, cause: Outcome) -> Outcome {
    if cause.category() == Category::Fatal {
        cause
    } else {
        top.caused_by(cause)
    }
}
