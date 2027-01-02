// SPDX-License-Identifier: AGPL-3.0-only

//! The Lab's rescue and installation module (Workflow #434 LAB-3; `contracts/lab-two-entries.md`
//! §5 to §7; `contracts/lab-operations.json`, the rows of module `rescue`; register §1.287,
//! "Slice LAB-3").
//!
//! - **Words.** The table's rows; actinglab's CLI module and `serve --stdio` parse them
//!   (`apps/actinglab/src/cli_module/words.rs`) and hand the operation's name and parameters here.
//!   [`SERVED`] lists the rows this slice serves; a row whose source command is not built yet
//!   (`actingctl install` has no `config`, `instance`, `pack`, `new`, `prepare`, `convert` or
//!   `clean` before INST-3 to INST-6 and R-15c to R-15e) is not offered.
//! - **Where.** Every operation acts on the root of the program that runs it
//!   ([`actingcommand_lab_ops::locate`]); there is no `--root` and no `--state-root` (§7, §9.3), and
//!   a caller's `--root` or `--state-root` is refused as an unknown argument.
//! - **The initiator** (§4.3, §5). Every journal an operation writes records the initiator of the
//!   process ([`Face::Rescue`]); `unlock` passes it as actingd's `--actor`. The confirmation
//!   parameters are gone: no `--plan <id>` for an apply (`deploy`, `rollback` and `place` plan and
//!   apply in one call; `--plan` alone asks for the plan only), no `--accept-ledger-one-way` (a
//!   one-way update is journalled `one_way: true`), no `--known-pause` (every pause found on an
//!   instance is kept and listed), no `--ack-guard`; a confirmation parameter given anyway is
//!   `actingctl_usage_invalid` (`unknown`).
//! - **Only its own hold** (§5; LAB-3 fix 1). A hold of the module never takes a pause it did not
//!   set (`down --reason` refuses a reason an instance shows, `hold_not_owned`), keeps a global
//!   pause, and hands back only what its own pause step paused, each pause while it still shows
//!   the hold's reason, in any owner epoch (fix 2: the Runtime's restore numbers the pauses anew);
//!   `release-hold` of a reason no journal of the module recorded is `hold_not_owned`, and no
//!   answer's `next` names another party's hold. A refusal after the module paused something and
//!   before anything changed on disk hands its pauses back at once; an answer whose hold stays
//!   says `kept: true` and names the ways out that work today (`ways_out`). The running image of
//!   the module itself is renamed aside like `actingctl.exe`.
//! - **Guards report** (§6). A guard that fails or is not evaluated is noted
//!   (`install_caveat_noted`, `guard_failed`, `install_guards`) and the operation goes on; a start
//!   waits for memory up to `install.start.memory_wait_ms` and goes on (open point 4).
//! - **The composites** (§7): `deploy` (stage, plan, stop with hold, apply, start, alive,
//!   release), `config replace` and `config restore` (guards, stop with hold, the file swapped with
//!   the replaced one kept, check-config before anything changes, start, alive, release), `place`
//!   (`crate::install::place`) and `alive`. The download stays outside the Lab.
//! - **`instance add`** (Workflow #421 INST-5, first slice; register §1.300): an emulator
//!   instance composed into a candidate (`crate::install::instance_add`) and committed by `config
//!   replace`'s own path; after the start the new instance is paused with its own reason,
//!   `instance.added`, before the hold is handed back, and stays paused until a person resumes it.
//!   Workflow #421 INST-5b: the hold also sets one global pause of its own before the close
//!   (unless a global pause is in effect), which the Runtime restores at its start, so the new
//!   instance is never unpaused; the release hands it back after the new instance's pause.
//!   Workflow #453 S3: with no Runtime answering, after the update path's stopped rule
//!   (`install::launch::refuse_running`), the candidate's new entry declares `start_paused: true`
//!   and the swap alone commits it; the Runtime's next start holds the instance with
//!   `instance.added`. `config replace` and `config restore` apply the same rule when no Runtime
//!   answers. Workflow #479 INST-H: `instance add --handset ios` adds an iOS handset bound by its
//!   phone's key, and `instance device` (a running Runtime only) changes what device drives an
//!   instance; each commits the private binding file with the configuration ([`commit`]).
//!   Workflow #479 INST-HA: `--handset android` too, an Android handset bound by its adb row's
//!   key. Workflow #513 B1-2: a running Runtime that applies an added instance (`runtime-client`
//!   21) takes an emulator without a restart: dry run, swap, apply and one read of its status
//!   (`crate::install::instance_change`), no hold and no pause of another instance. Workflow #513
//!   B1-H2: and an Android handset with its binding row, the binding file swapped in before the
//!   configuration on that path alone ([`hot`]); an iOS handset takes the restart.
//! - **`instance remove <alias>`** (Workflow #513 B1-3b; the coordinator's rulings 88 to 96 on
//!   board #513): an instance taken out of the root's configuration while the Runtime runs, without
//!   a restart only ([`instance_remove`]): its candidate (`crate::install::instance_remove`), the
//!   dry run, the hold of that one instance (`instance.removing`), the swap, the apply and one read
//!   of the Runtime's status (`crate::install::instance_change`). What the Runtime takes only with a
//!   restart, and a Runtime stopped or one that does not serve the request, is refused with
//!   nothing held or swapped, `next` naming `config replace` of the candidate. Hot slice 5
//!   (`contracts/install-cli.md`, "The applications of one phone"): a handset's too, its row of the
//!   private binding file with it.
//! - **`config replace` without a restart** (Workflow #513 B1-4; `contracts/install-cli.md`,
//!   "Replacing the configuration without a restart"; `config restore` alike): a running Runtime that
//!   applies a change is asked, before anything is held, what the file changes; one instance's entry
//!   changed in members it takes is swapped in and applied ([`hot_change`]), that instance alone
//!   held first when a member needs it quiet; everything else restarts as before, the step
//!   `dry_run` naming the keys that need it.
//! - **`instance device` without a restart** (Workflow #513, since 0.12.201;
//!   `contracts/install-cli.md`, "Between an emulator and a handset without a restart"): a running
//!   Runtime that takes an application moved between an emulator and a handset is asked to apply it
//!   ([`hot_device`]): that application held before a file is moved and left held, for a person to
//!   resume; what requires a restart is refused with `--hot-only`, committed as before otherwise.
//! - **The binding** (Workflow #434 LAB-6S2-B1; §2.4, §4.3). A request the module sends to a
//!   running Runtime keeps the CLI envelope `actingctl install`'s requests carry
//!   (`crate::install::runtime`), and its connection binds the Lab channel with the module's word,
//!   the one its journals record: `Lab-CLI`, `Lab-制包`, `Lab-救急`, or `Lab-MCP` for the Lab's MCP
//!   server, `serve --stdio --front mcp` and the detached run. None of the module's requests
//!   writes a record that carries a channel, and the receipt of each names the channel the map M of
//!   LAB-6S2-M gives, without the word: `cli`, as on 0.12.58, or `mcp` under `Lab-MCP`, where
//!   0.12.58 named `cli`. `actingctl install` kept the CLI channel without a word until
//!   LAB-6S2-B2, which binds it to the Lab channel with actingctl's word, `Lab-CLI`.
//! - **The MCP rows** (Workflow #434 LAB-5G5b; register §1.287, "Slice LAB-5G5b";
//!   `contracts/install-cli.md`, "The MCP entry"), read only, on the module's own root: `mcp plan`
//!   (the plan the entry's second generation asks, `entry_protocol` 2,
//!   `crate::install::mcp_entry::plan_g2`), `mcp entries` (the entries' status files of both
//!   generations, `crate::install::mcp_entry::entries`) and `mcp config` (the second
//!   generation's registration snippet, `crate::install::mcp_config`). The first generation's
//!   `actingctl mcp-entry plan|list` and `mcp-config` answer as before.
//! - **`emulators`** (Workflow #453 S10; `contracts/emulator-control.md`, "Offline instance
//!   discovery"), read only, offline: the live build's `actingd discover` of the module's own root,
//!   its report the answer.
//! - **`vision manifest`** and **`vision check`** (Workflow #453 S7;
//!   `contracts/vision-model-folders.md`, "The manifest"), read only, offline: the live build's
//!   `actingd vision manifest|check`, each ended at its bound; `vision check` also joins the models
//!   the packs of each game root need, from the Tools' `standard-pack check` of the root.
//! - **`vision place --from <dir>`** (Workflow #453 S9; `crate::install::vision`): the files of the
//!   configured vision root's manifest it lacks or holds with another SHA-256, verified below the
//!   folder a person gives before anything is written and placed while the Runtime is stopped, in
//!   one journalled operation; nothing is fetched.
//! - **`external-runner`** and **`external-runner check [<runner>]`** (External runners E2;
//!   `crate::install::external_runner`), read only, whether or not a Runtime runs: the programs the
//!   root's configuration registers, and every file of theirs with its state now. With `--config
//!   <file>` they read that candidate instead, which needs no root and asks no Runtime
//!   ([`against_candidate`]).
//! - **`external-runner add`**, **`external-runner remove <runner>`** and **`external-runner update
//!   <runner>`** (External runners E3; `crate::install::runner_edit`,
//!   `crate::install::runner_change`): one entry of those programs changed in the root's
//!   configuration ([`external_runner_change`]). A running Runtime takes it without a restart, no
//!   instance paused; what only a restart would take stops the command, which names `config
//!   replace` of the candidate and never restarts by itself; with none running the file alone is
//!   replaced. `--plan` writes nothing; `--config <file>` changes that candidate instead. External
//!   runners L1: `add` registers a runner for one application and attaches it to that one in the same
//!   change, `update` gives it to another or follows its program to another folder, a removal takes
//!   both back; and an `instance remove` of an application a runner is attached to names that removal
//!   first.
//! - **`external-runner inspect <folder>`** (External runners L2; `crate::install::runner_inspect`),
//!   read only, whether or not a Runtime runs: which program is in that folder, by the declarations
//!   there are, and what an `add` of it would register; `--config <file>` as the list's.
//! - **`external-runner host place <zip> --sums <file>`** and **`external-runner host list`** (External
//!   runners L3; `crate::install::runner_host`), whether or not a Runtime runs: one version of the host
//!   that runs such a program placed in a new folder of the root from an attachment on this machine,
//!   checked whole before anything is written, in one journalled operation; and the versions placed
//!   there with the registered runners that use each, read only, and with `--verify` whether each is
//!   still what was placed. No registration changes.

use crate::agent_channel::{self, Answer as Answered};
use crate::cli_line::{self, Exit};
use crate::codes::{
    ActingctlCode, ArgumentProblem, InstallCaveat, InstallLocation, InstallRefusal,
};
use crate::install::deploy::{self, HoldStart};
use crate::install::files;
use crate::install::hold::{self, DeadlinePauses, HoldInputs, OwnedHold};
use crate::install::host::{Host, SystemHost};
use crate::install::journal::{self, Operation, StepKind, StepState};
use crate::install::lock::WriterLock;
use crate::install::manifest::{Half, MANIFEST_FILE};
use crate::install::plan::{self, Loaded};
use crate::install::postcheck;
use crate::install::programs::{self, Deadline};
use crate::install::runtime::{Drained, PauseFailed, Resumed};
use crate::install::state::{KindLocation, Paths};
use crate::install::{
    self, Answer, Face, config_swap, external_runner, instance_add, instance_change,
    instance_device, instance_remove, place, runner_change, runner_edit, runner_host,
    runner_inspect, update,
};
use crate::rescue_reads;
use crate::runtime_start;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{
    Category, CauseRelation, IoOp, Outcome, OutcomeEnvelope, RawSource,
};
use actingcommand_contract::{
    DEVICE_BINDING_MEMBER, InstanceChange, InstanceChangeKind, SchedulingPauseReason,
};
use actingcommand_lab_ops::core_reads::{
    Handed, Params, Part, ROOT_FLAG, STATE_ROOT_FLAG, Written,
};
use actingcommand_lab_ops::devices;
use actingcommand_lab_ops::diagnose::same_directory;
use actingcommand_lab_ops::initiator::{self, Initiator};
use actingcommand_lab_ops::locate::{self, Location};
use actingcommand_lab_ops::packs::ROOT_CONFIG_FILE;
use actingcommand_runtime_client::ClientCode;
use actingcommand_runtime_config::EXTERNAL_RUNNERS;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The developer text of a refused command line of the rescue module (Workflow #434 CLI-HELP: it
/// names `actinglab help`, where it named the table's contract file).
const USAGE: &str = "usage: actinglab [--json] <rescue operation> [<positionals>] \
     [--<option> <value>] [--<switch>]; actinglab help lists the rows of module \
     rescue; no --root, no --state-root: the root is the one actinglab runs from";

/// The rows of module `rescue` this slice serves, by the table's name (Workflow #421 INST-5: and
/// `instance add`; Workflow #434 LAB-5G5b: and the three MCP rows; Workflow #453 S10: and
/// `emulators`; Workflow #453 S7: and `vision manifest` and `vision check`; Workflow #453 S4: and
/// `new`; Workflow #453 S9: and `vision place`; Workflow #453 S12: and `state-root claim`; Workflow
/// #513 B1-3b: and `instance remove`; External runners E2: and `external-runner` and
/// `external-runner check`; External runners E3: and `external-runner add`, `external-runner remove`
/// and `external-runner update`; External runners L2: and `external-runner inspect`; External runners
/// L3: and `external-runner host place` and `external-runner host list`).
pub const SERVED: [&str; 51] = [
    "up",
    "restart",
    "down",
    "alive",
    "deploy",
    "rollback",
    "undo",
    "op status",
    "op resume",
    "leftovers",
    "guards",
    "release-hold",
    "release verify",
    "release stage",
    "adopt",
    "new",
    "config replace",
    "config restore",
    "instance add",
    "instance device",
    "instance binding",
    "instance group-binding",
    "instance remove",
    "place",
    "unlock",
    "state-root claim",
    "check-config",
    "ledger verify",
    "emulators",
    "vision manifest",
    "vision check",
    "vision place",
    external_runner::LIST_ROW,
    external_runner::CHECK_ROW,
    runner_inspect::ROW,
    runner_edit::ADD_ROW,
    runner_edit::REMOVE_ROW,
    runner_edit::UPDATE_ROW,
    runner_host::PLACE_ROW,
    runner_host::LIST_ROW,
    "watchdog install",
    "watchdog uninstall",
    "agent add",
    "agent remove",
    "agent list",
    "agent claude-hook",
    "agent claude-register",
    "agent notice",
    "mcp config",
    "mcp entries",
    "mcp plan",
];

/// Whether this slice serves the rescue row `name`.
pub fn serves(name: &str) -> bool {
    SERVED.contains(&name)
}

/// The parameters a caller may never give the rescue module: the root and the state root (§7,
/// §9.3) and the confirmations (§5, §6). Each is refused as an unknown argument.
pub(crate) const REFUSED_PARAMETERS: [&str; 7] = [
    "root",
    "state_root",
    "accept_ledger_one_way",
    "ui_confirmed",
    "via",
    "known_pause",
    "ack_guard",
];

/// Where and as whom an operation runs, and what it reads the machine through.
pub(crate) struct Context<'a> {
    pub(crate) host: &'a dyn Host,
    pub(crate) location: &'a Location,
    pub(crate) initiator: Initiator,
}

impl Context<'_> {
    fn face(&self) -> Face {
        Face::Rescue(self.initiator)
    }

    /// The root as a command word of the installer.
    fn root_word(&self) -> String {
        self.location.root.to_string_lossy().into_owned()
    }

    fn paths(&self, operation: InstallLocation) -> Result<Paths, Outcome> {
        Paths::resolve(&self.location.root).map_err(|cause| {
            install::refusal(operation, InstallRefusal::StateInvalid)
                .path(&self.location.root)
                .caused_by(cause)
        })
    }

    /// An `actingctl install` command (the words after `install`) run with the module's face.
    fn install(&self, words: &[String]) -> Answer {
        // Workflow #434 LAB-5B1b: test builds keep each command line handed on ([`installed`]).
        #[cfg(test)]
        installed::record(words);
        let words = words.iter().map(String::as_str).collect::<Vec<_>>();
        install::execute_as(&words, self.host, self.face())
    }
}

/// Runs the rescue row `name` with `params` (the members the table's parser gives) for the root
/// `location`, as the initiator `initiator`, on the machine.
pub fn answer(
    name: &str,
    params: &Map<String, Value>,
    location: &Location,
    initiator: Initiator,
) -> Answered {
    answer_with(
        &Context {
            host: &SystemHost::of(Some(initiator)),
            location,
            initiator,
        },
        name,
        params,
    )
}

/// [`answer`] on `context`'s machine.
pub(crate) fn answer_with(
    context: &Context<'_>,
    name: &str,
    params: &Map<String, Value>,
) -> Answered {
    // Workflow #453 S4: `new` acts on the root it names, not on this one.
    if name == crate::install::new::ROW {
        return answer_new(context.host, context.initiator, params);
    }
    if let Some(refused) = refused_parameter(params) {
        return Answered::Line(cli_line::failure(&refused, Some(USAGE)));
    }
    let own = || -> Result<Option<PathBuf>, Outcome> { Ok(Some(context.location.config.clone())) };
    let root = Some(context.location.root.as_path());
    if let Some(answered) = against_candidate(context.host, &own, root, name, params) {
        return answered;
    }
    // Workflow #434 LAB-5B1b: each row through its constant (`crate::rescue_reads`), which its code
    // reads the parameters through and builds a command line from.
    if let Some(handed) = rescue_reads::agent(name) {
        return agent(context, handed, params);
    }
    if let Some(handed) = rescue_reads::installer(name) {
        return Answered::Line(match name {
            "down" => down(context, handed, params),
            "op status" => op_status(context, handed, params),
            "op resume" => op_resume(context, handed, params),
            _ => installer(context, handed, params),
        });
    }
    let Some(params) = rescue_reads::read_here(name, params) else {
        return Answered::Line(unknown_row(name));
    };
    Answered::Line(match name {
        "restart" => restart(context),
        "alive" => alive(context, params),
        "deploy" => deploy(context, params),
        "rollback" => rollback(context, params),
        "config replace" => config_swap(context, params, false),
        "config restore" => config_swap(context, params, true),
        "instance add" => instance_add(context, params),
        "instance device" => instance_device(context, params),
        "instance binding" => {
            let changed = context
                .paths(InstallLocation::InstanceBinding)
                .and_then(|paths| {
                    install::instance_binding::change(
                        context.host,
                        &paths,
                        &context.location.state_root,
                        context.initiator,
                        params,
                    )
                });
            line(context, changed.unwrap_or_else(Answer::new))
        }
        "instance group-binding" => {
            let changed = context
                .paths(InstallLocation::InstanceGroupBinding)
                .and_then(|paths| {
                    install::instance_binding::change_group(
                        context.host,
                        &paths,
                        &context.location.state_root,
                        context.initiator,
                        params,
                    )
                });
            line(context, changed.unwrap_or_else(Answer::new))
        }
        "instance remove" => instance_remove(context, params),
        "place" => place(context, params),
        "unlock" => unlock(context),
        "state-root claim" => state_root_claim(context, params),
        "check-config" => check_config(context, params),
        "ledger verify" => ledger_verify(context),
        "emulators" => emulators(context),
        "vision manifest" => vision_manifest(context, params),
        "vision check" => vision_check(context),
        // Workflow #453 S9: the files the vision root lacks, placed from a folder while stopped.
        "vision place" => crate::install::vision::row(context, params),
        // External runners E2: with `--config` answered above.
        external_runner::LIST_ROW => external_runner::list_row(context),
        external_runner::CHECK_ROW => external_runner::check_row(context, params),
        // External runners L2: the same.
        runner_inspect::ROW => runner_inspect::row(context, params),
        // External runners L3: the hosts of the programs, placed in the root.
        runner_host::PLACE_ROW => runner_host::place_row(context, params),
        runner_host::LIST_ROW => runner_host::list_row(context, params),
        // External runners E3: the same.
        runner_edit::ADD_ROW | runner_edit::REMOVE_ROW | runner_edit::UPDATE_ROW => {
            external_runner_change(context, name, params)
        }
        "watchdog install" => watchdog(context, crate::watchdog::Asked::Install),
        "watchdog uninstall" => watchdog(context, crate::watchdog::Asked::Uninstall),
        "mcp plan" => mcp_plan(context, params),
        "mcp entries" => mcp_entries(context, params),
        "mcp config" => mcp_config(context, params),
        _ => unknown_row(name),
    })
}

/// External runners E2: the rows `external-runner` and `external-runner check` against the candidate
/// configuration `--config` names, as `devices bind --config` reads one: neither the root's
/// configuration nor its Runtime is read. `None` for every other row, and without the option.
/// External runners E3: the rows that change an entry change it in that candidate, which is never
/// `own`, the located root's own configuration; only they ask which that is. External runners L2: and
/// `external-runner inspect` looks beside the runners of that candidate. External runners L3: it and an
/// `add` look for a declaration among the hosts placed in `root`, the install root the program runs in,
/// when it runs in one.
fn against_candidate(
    host: &dyn Host,
    own: runner_edit::OwnConfig<'_>,
    root: Option<&Path>,
    name: &str,
    params: &Map<String, Value>,
) -> Option<Answered> {
    let change = runner_edit::Action::of(name);
    let reads = [
        external_runner::LIST_ROW,
        external_runner::CHECK_ROW,
        runner_inspect::ROW,
    ];
    if change.is_none() && !reads.contains(&name) {
        return None;
    }
    let read = rescue_reads::read_here(name, params)?;
    let candidate = Path::new(text(read, external_runner::CONFIG)?);
    Some(Answered::Line(match change {
        Some(action) => runner_edit::against_candidate(host, own, root, action, read, candidate),
        None if name == runner_inspect::ROW => {
            runner_inspect::against_candidate(read, candidate, root)
        }
        None => external_runner::against_candidate(name, read, candidate),
    }))
}

/// The refusal of a name that is no row the module serves.
fn unknown_row(name: &str) -> Exit {
    cli_line::failure(
        &cli_line::usage_invalid(Some(name), ArgumentProblem::Unknown),
        Some(USAGE),
    )
}

/// The first parameter the module never takes, as its refusal (`actingctl_usage_invalid`,
/// `unknown`, the flag as the caller wrote it).
fn refused_parameter(params: &Map<String, Value>) -> Option<Outcome> {
    params
        .keys()
        .find(|name| REFUSED_PARAMETERS.contains(&name.as_str()))
        .map(|name| {
            cli_line::usage_invalid(
                Some(format!("--{}", name.replace('_', "-")).as_str()),
                ArgumentProblem::Unknown,
            )
        })
}

// Workflow #434 LAB-5B1b: each reads by name through the row's constant ([`Params`]).

fn text<'a>(params: Params<'a>, name: &str) -> Option<&'a str> {
    params.get(name).and_then(Value::as_str)
}

fn switch(params: Params<'_>, name: &str) -> bool {
    params.get(name).and_then(Value::as_bool).unwrap_or(false)
}

/// The row's parameters but those in `declared` (which the caller maps itself), as the source
/// command takes them: `--name value`, or `--name` for a switch that is set. Workflow #434
/// LAB-5A: the row declares them all (before it, they were the further flags of a row with
/// `params_more`); a switch given `false`, which only `serve --stdio` can give, is not written.
/// LAB-5A fix 1: and the one flag the command line still hands on undeclared, `op status
/// --operation <op>` (actinglab's `words::KEPT_FLAGS`), written as before. Workflow #434
/// LAB-5B1b: written where a handed row's constant has `Part::Further`, `declared` the parameters
/// its other parts placed.
fn further_flags(params: &Map<String, Value>, declared: &[&str]) -> Vec<String> {
    let mut words = Vec::new();
    for (name, value) in params {
        if declared.contains(&name.as_str()) {
            continue;
        }
        let flag = format!("--{}", name.replace('_', "-"));
        let values = match value {
            Value::Array(items) => items.clone(),
            other => vec![other.clone()],
        };
        for value in values {
            match value {
                Value::Bool(true) => words.push(flag.clone()),
                Value::Bool(false) => {}
                Value::String(text) => {
                    words.push(flag.clone());
                    words.push(text);
                }
                other => {
                    words.push(flag.clone());
                    words.push(other.to_string());
                }
            }
        }
    }
    words
}

/// An installer row: the command line its constant gives ([`installer_line`]), run with the
/// module's face.
fn installer(context: &Context<'_>, handed: &'static Handed, params: &Map<String, Value>) -> Exit {
    let words = installer_line(handed, params, &context.root_word());
    line(context, context.install(&words))
}

/// Workflow #453 S12: the member of `op status` that names the state root.
const STATE_ROOT_MEMBER: &str = "state_root";
/// Workflow #453 S12 fix round 1: `op status`'s switch that asks for that member.
const STATE_ROOT_INSTALLATION: &str = "state_root_installation";
/// The member of `install status` that names an unfinished operation (`null` when there is none).
const UNFINISHED_MEMBER: &str = "unfinished";

/// `op status`: the installer's `install status` with the module's face. Workflow #453 S12 fix
/// round 1 (the coordinator's ruling after the review): only when the caller asks with the switch
/// `state_root_installation` does it also answer the read-only member `state_root`
/// ([`state_root_installation`]), which runs the live build's check-config. Without the switch it
/// starts no process and answers exactly what it answered before the slice. With it, while
/// `install status` names an unfinished operation, the answer is the status without the member,
/// and no process is started: the update path refuses or waits for any actingd under the root
/// (`install::launch::refuse_running` and `others_ended`, the plan's running images), so a
/// check-config started while an operation runs, which its answer tells the caller to follow with `op
/// status`, could refuse it or keep its Runtime closed longer; the answer's own `unfinished` says why
/// the member is not there. `actingctl install status` is unchanged.
fn op_status(context: &Context<'_>, handed: &'static Handed, params: &Map<String, Value>) -> Exit {
    if !switch(
        rescue_reads::handing(handed, params),
        STATE_ROOT_INSTALLATION,
    ) {
        return installer(context, handed, params);
    }
    let words = installer_line(handed, params, &context.root_word());
    let mut answer = context.install(&words);
    let unfinished = answer
        .members
        .get(UNFINISHED_MEMBER)
        .is_some_and(|operation| !operation.is_null());
    if !unfinished && answer.outcome.category() <= Category::Info {
        answer.members.insert(
            STATE_ROOT_MEMBER.to_owned(),
            state_root_installation(context),
        );
    }
    line(context, answer)
}

/// `op resume`: the installer's `install resume` with the module's face. Workflow #515
/// START-ROLLBACK fix round 2: of a `config_replace` operation whose return to the file it replaced
/// stops again (`install_operation_interrupted`, the operation still unfinished), the answer says
/// where the return stands as the command's own answer did ([`deploy::config_rollback_stopped`]):
/// `operation_id`, `rollback` with `stopped_at`, the hold kept and `next` naming `op resume`. Since
/// 0.12.195 the finished change of an external runner names the tasks a pause still holds over it as
/// its own command would have ([`runner_change::resumed_paused_tasks`]). Any
/// other answer is the installer's, as before.
fn op_resume(context: &Context<'_>, handed: &'static Handed, params: &Map<String, Value>) -> Exit {
    let words = installer_line(handed, params, &context.root_word());
    let mut answer = context.install(&words);
    if answer
        .outcome
        .is(ActingctlCode::InstallOperationInterrupted)
        && let Some(operation_id) = text(rescue_reads::handing(handed, params), "op")
        && let Ok(paths) = context.paths(InstallLocation::Resume)
        && let Some(members) = deploy::config_rollback_stopped(
            context.host,
            &paths,
            &context.location.state_root,
            operation_id,
        )
    {
        answer.members.extend(members);
    }
    if answer.outcome.category() <= Category::Info
        && let Some(operation_id) = text(rescue_reads::handing(handed, params), "op")
        && let Ok(paths) = context.paths(InstallLocation::Resume)
        && let Some(paused) =
            runner_change::resumed_paused_tasks(context.host, &paths, operation_id)
    {
        answer
            .members
            .insert(runner_change::PAUSED_TASKS.to_owned(), paused);
    }
    line(context, answer)
}

/// Workflow #453 S12: the state root of the root's configuration, `path`, and its installation
/// state as the live build's check-config of that configuration (`--install-root <root>`) reports
/// it, `installation`: its report member `state_root_installation` when it passes
/// (`claimed_by_this`, `unclaimed`, `not_installed`; `null` from a build before 0.12.60, which
/// reports none), else `null` with the check's refusal or failure as `check_config` (another
/// installation's record is `state_root_installation_mismatch`, a file that cannot be read
/// `state_root_installation_record_invalid`, each at stage `config_state_root`). Read only.
fn state_root_installation(context: &Context<'_>) -> Value {
    const STATUS: InstallLocation = InstallLocation::Status;
    let path = files::plain(&context.location.state_root);
    let checked = configuration(context, STATUS).and_then(|(_, settings)| {
        programs::check_config(
            context.host,
            &context.location.root.join(Half::Runtime.dir()),
            &context.location.config,
            Some(&context.location.root),
            Deadline::check_config(&settings),
        )
        .map_err(|failure| {
            failure.onto(install::refusal(
                STATUS,
                InstallRefusal::CheckConfigUnanswered,
            ))
        })
    });
    match checked {
        Ok(checked) if checked.passed() => json!({
            "path": path,
            "installation": checked
                .report
                .get("state_root_installation")
                .cloned()
                .unwrap_or(Value::Null),
        }),
        Ok(checked) => json!({
            "path": path,
            "installation": Value::Null,
            "check_config": cli_line::warning(&checked.received),
        }),
        Err(failure) => json!({
            "path": path,
            "installation": Value::Null,
            "check_config": cli_line::warning(&failure),
        }),
    }
}

/// Workflow #434 LAB-5B1b: the command line the installer row `handed` gives for `params`: its
/// command's words, then each part in its place (`--root` and the root; a parameter under its flag
/// when it is given as text), then, with `Part::Further`, every member no part placed, in the
/// order given, under the flag of its name ([`further_flags`]: the row's `Written::Each`
/// parameters and the installer's own `--operation` that `op status`'s command line hands on).
/// Before the slice each arm gave its command's words, whether it took the root and its
/// parameters' flags itself, in the same order and forms.
fn installer_line(handed: &'static Handed, params: &Map<String, Value>, root: &str) -> Vec<String> {
    let read = rescue_reads::handing(handed, params);
    let mut words = handed
        .command
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let mut placed = Vec::new();
    for part in handed.parts {
        match *part {
            Part::Root => {
                words.push(ROOT_FLAG.to_owned());
                words.push(root.to_owned());
            }
            Part::Param(name, Written::Flag(flag)) => {
                placed.push(name);
                // MCP-OPTIONAL: a boolean option is its flag and `true` or `false`, as it is on the
                // command line: a `false` is never left out.
                let value = match read.get(name) {
                    Some(Value::String(value)) => value.clone(),
                    Some(Value::Bool(value)) => value.to_string(),
                    _ => continue,
                };
                words.push(flag.to_owned());
                words.push(value);
            }
            // Workflow #453 S12 fix round 1: a parameter the module reads itself (`op status`'s
            // `state_root_installation`) is placed and never handed on.
            Part::Param(name, Written::Beside) => placed.push(name),
            Part::Further => words.extend(further_flags(params, &placed)),
            // Written with `Part::Further`, in the order given; no installer row has another part.
            _ => {}
        }
    }
    words
}

/// The line of an installer answer, in the module's words: `next` names the module's operations,
/// and a usage refusal the module's usage.
fn line(context: &Context<'_>, answer: Answer) -> Exit {
    install::print(module_answer(context, answer))
}

pub(crate) fn module_answer(context: &Context<'_>, mut answer: Answer) -> Answer {
    let notes = translate_next(context, &mut answer.members);
    answer.outcome = plan::with_notes(answer.outcome, &notes);
    if answer.text.is_some() {
        answer.text = Some(USAGE);
    }
    answer
}

/// The `next` forms of an answer in the module's words: `install start` is `up`, `install
/// release-hold --reason <r>` is `release-hold <r>`, `install undo --operation <id>` is `undo
/// <id>`, `install status` is `op status`. Workflow #434 LAB-3 fix 1: a `release-hold` of a hold
/// the module does not own (an `actingctl install` operation's, which `op status` or `op resume`
/// may answer) is never suggested: the module would refuse it. Fix 2: beside the module's own
/// `release-hold <r>` of a hold it owns, the ways out that work today ([`ways_out`]). Fix 3: a hold
/// whose ownership cannot be read (a reason that does not parse, a root or an operations folder
/// that cannot be read) is not suggested either, and is not dropped silently: the notes returned,
/// one per such hold, say so ([`ownership_unconfirmed`]); the caller links them to its answer.
fn translate_next(context: &Context<'_>, members: &mut Map<String, Value>) -> Vec<Outcome> {
    let mut notes = Vec::new();
    let Some(Value::Object(next)) = members.get_mut("next") else {
        return notes;
    };
    for form in next.values_mut() {
        if let Some(words) = form.as_array()
            && let Some(module) = module_form(words)
        {
            *form = module;
        }
    }
    let mut owned = Vec::new();
    next.retain(|_, form| match form.as_array().map(Vec::as_slice) {
        Some([Value::String(verb), Value::String(given)]) if verb == "release-hold" => {
            let reason = match SchedulingPauseReason::new(given.as_str()) {
                Ok(reason) => reason,
                Err(error) => {
                    notes.push(ownership_unconfirmed(None, Outcome::new(error.code())));
                    return false;
                }
            };
            match own_hold(context, &reason) {
                Ok(Some(hold)) => {
                    owned.push((reason, hold));
                    true
                }
                Ok(None) => false,
                Err(cause) => {
                    notes.push(ownership_unconfirmed(Some(&reason), cause));
                    false
                }
            }
        }
        _ => true,
    });
    for (reason, hold) in &owned {
        ways_out(context, next, reason, hold);
    }
    if next.is_empty() {
        members.remove("next");
    }
    notes
}

/// Workflow #434 LAB-3 fix 1: the hold `reason` if it is the module's own in the root: one of its
/// journals recorded it in its pause step (`install::deploy::owned_hold`), with what the hold
/// paused; `None` when no journal of the module recorded it. Fix 3: a root or an operations
/// folder that cannot be read is the failure, not "not owned".
fn own_hold(
    context: &Context<'_>,
    reason: &SchedulingPauseReason,
) -> Result<Option<OwnedHold>, Outcome> {
    let paths = Paths::resolve(&context.location.root)?;
    deploy::owned_hold(context.host, &paths, reason, None)
}

/// Workflow #434 LAB-3 fix 3: the note of a `release-hold` left out of `next` because whether the
/// hold is the module's own could not be read: `install_caveat_noted` of `install_release_hold`
/// with `install_caveat` `hold_ownership_unconfirmed`, the hold's reason as `hold_reason` when it
/// parses, and the failure that kept it from being read as its cause.
fn ownership_unconfirmed(reason: Option<&SchedulingPauseReason>, cause: Outcome) -> Outcome {
    let note = install::caveat(
        InstallLocation::ReleaseHold,
        InstallCaveat::HoldOwnershipUnconfirmed,
    );
    let note = match reason {
        Some(reason) => note.hold_reason(reason.as_str().to_owned()),
        None => note,
    };
    note.caused_by(cause)
}

/// Workflow #434 LAB-3 fix 2 (install-cli.md, "The Lab's rescue module", "Ways out of a kept
/// hold"): the ways out of the module's own hold `reason` beside its `release-hold <r>`. Workflow
/// #434 LAB-7 (contracts/lab-two-entries.md §7): actingctl's forms are gone with it, and the Lab's
/// core rows stay: `resume`, for each instance the hold's pause step paused that the running
/// Runtime shows paused with the reason now, the core `resume <alias>`. No form names another
/// reason or an instance whose pause shows one; without a status read there is no `resume`.
/// Workflow #421 INST-5b: `resume_global`, the core global `resume`, when the running Runtime
/// shows the hold's own global pause ([`hold::own_global`]); the module's `release-hold` hands it
/// back too.
fn ways_out(
    context: &Context<'_>,
    next: &mut Map<String, Value>,
    reason: &SchedulingPauseReason,
    owned: &OwnedHold,
) {
    let Ok(Some(seen)) = context.host.runtime().status(&context.location.state_root) else {
        return;
    };
    let resume = seen
        .instances
        .iter()
        .filter(|instance| {
            owned.paused.contains(&instance.alias)
                && instance
                    .pause
                    .as_ref()
                    .is_some_and(|pause| &pause.reason == reason)
        })
        .map(|instance| json!(["resume", instance.alias]))
        .collect::<Vec<_>>();
    if !resume.is_empty() {
        next.insert("resume".to_owned(), Value::Array(resume));
    }
    if hold::own_global(&seen, reason, owned).is_some() {
        next.insert("resume_global".to_owned(), json!(["resume"]));
    }
}

fn module_form(words: &[Value]) -> Option<Value> {
    let words = words
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    let after = |flag: &str| {
        words
            .windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1])
    };
    match words.get(..2)? {
        ["install", "start"] => Some(json!(["up"])),
        ["install", "release-hold"] => Some(json!(["release-hold", after("--reason")?])),
        ["install", "undo"] => Some(json!(["undo", after("--operation")?])),
        ["install", "status"] => Some(json!(["op", "status"])),
        _ => None,
    }
}

/// A hold reason of the module's own: `lab-<word>-<unix ms>`, one per operation, so that the
/// release hands back only that operation's hold (`word` names the operation: `deploy`, `down`).
fn hold_reason(context: &Context<'_>, word: &str) -> Result<SchedulingPauseReason, Outcome> {
    SchedulingPauseReason::new(format!("lab-{word}-{}", context.host.now_unix_ms()))
        .map_err(|error| Outcome::new(error.code()))
}

/// `restart`: `actingctl restart` for the root, with its configuration.
fn restart(context: &Context<'_>) -> Exit {
    runtime_start::restart_located(
        &context.location.root,
        &context.location.config,
        Some(context.initiator),
    )
}

/// `down [--reason <r>]`: the formal stop with its hold (`install stop`, its constant `handed`);
/// without `--reason` the hold's reason is the module's own.
fn down(context: &Context<'_>, handed: &'static Handed, params: &Map<String, Value>) -> Exit {
    let mut given = params.clone();
    if text(rescue_reads::handing(handed, params), "reason").is_none() {
        match hold_reason(context, "down") {
            Ok(reason) => {
                given.insert(
                    "reason".to_owned(),
                    Value::String(reason.as_str().to_owned()),
                );
            }
            Err(outcome) => return cli_line::failure(&outcome, None),
        }
    }
    installer(context, handed, &given)
}

/// The probe period of `alive --wait` (the readiness probe's, fixed by the contract).
const ALIVE_POLL_MS: u64 = 500;

/// What `alive` read: whether the watchdog judges the Runtime alive, its decision, the report's
/// members and how long it waited.
struct Alive {
    alive: bool,
    outcome: Outcome,
    members: Map<String, Value>,
}

/// The watchdog's `status` of the root, read again every 500 ms until it decides
/// `watchdog_alive` or `wait_ms` has passed (once without a wait). Since 0.12.205 `asked` says
/// whether each read asks about the scheduled task too (`Asked::Status`) or not (`Asked::Alive`).
fn read_alive(context: &Context<'_>, asked: crate::watchdog::Asked, wait_ms: Option<u64>) -> Alive {
    let host = context.host;
    let since = host.now_unix_ms();
    loop {
        let answered = host.watchdog(asked, &context.location.root);
        let alive = answered.outcome.is(ActingctlCode::WatchdogAlive);
        let waited = host.now_unix_ms().saturating_sub(since);
        if alive || wait_ms.is_none_or(|wait| waited >= wait) {
            let mut members = match answered.line {
                Some(Value::Object(members)) => members,
                _ => Map::new(),
            };
            members.remove("outcome");
            members.insert("alive".to_owned(), Value::Bool(alive));
            members.insert("waited_ms".to_owned(), json!(waited));
            return Alive {
                alive,
                outcome: answered.outcome,
                members,
            };
        }
        host.pause_ms(ALIVE_POLL_MS);
    }
}

/// `alive [--wait <duration>]`: the watchdog's status and whether the Runtime is alive. Without
/// `--wait` the report's own decision is the top; with it, a Runtime not alive when the wait
/// ends refuses `runtime_not_running`, the decision as its link.
fn alive(context: &Context<'_>, params: Params<'_>) -> Exit {
    let wait_ms = match text(params, "wait").map(duration_ms) {
        Some(Some(ms)) => Some(ms),
        Some(None) => {
            return cli_line::failure(
                &cli_line::usage_invalid(Some("--wait"), ArgumentProblem::WrongType),
                Some(USAGE),
            );
        }
        None => None,
    };
    let read = read_alive(context, crate::watchdog::Asked::Status, wait_ms);
    if wait_ms.is_some() && !read.alive {
        let refusal = install::refusal(InstallLocation::Alive, InstallRefusal::RuntimeNotRunning)
            .path(&context.location.root)
            .link(CauseRelation::Related, read.outcome);
        return cli_line::receipt(read.members, &refusal, true);
    }
    cli_line::finish(Some(read.members), &read.outcome, false, None)
}

/// A duration as the table writes it (a whole number with `ms`, `s`, `m` or `h`), in ms.
fn duration_ms(text: &str) -> Option<u64> {
    let split = text.find(|character: char| !character.is_ascii_digit())?;
    let (number, unit) = text.split_at(split);
    let number = number.parse::<u64>().ok()?;
    match unit {
        "ms" => Some(number),
        "s" => number.checked_mul(1_000),
        "m" => number.checked_mul(60_000),
        "h" => number.checked_mul(3_600_000),
        _ => None,
    }
}

/// One step of a composite as its answer lists it: its name, its outcome and its members.
pub(crate) fn step(name: &str, outcome: &Outcome, members: Value) -> Value {
    json!({
        "step": name,
        "outcome": cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(actingcommand_contract::outcome::Detail::Full)),
        "result": members,
    })
}

/// A finished step of a composite from an installer answer, in the module's words (fix 3: its
/// outcome carries [`module_answer`]'s notes, its members the module's `next`).
fn answer_step(context: &Context<'_>, name: &str, answer: &Answer) -> Value {
    let translated = module_answer(context, answer.clone());
    step(name, &translated.outcome, Value::Object(translated.members))
}

/// A composite's answer: its steps so far and the top outcome; a step that refused or failed is
/// the top, its members (what stays, `next`) beside the steps.
fn composite_exit(
    context: &Context<'_>,
    steps: Vec<Value>,
    top: Outcome,
    mut members: Map<String, Value>,
) -> Exit {
    members.insert("steps".to_owned(), Value::Array(steps));
    let notes = translate_next(context, &mut members);
    let top = plan::with_notes(top, &notes);
    if top.category() > Category::Warning {
        return cli_line::receipt(members, &top, true);
    }
    cli_line::success(members, &top)
}

/// Whether an installer answer ended the composite: it refused or failed.
fn stops(answer: &Answer) -> bool {
    answer.outcome.category() > Category::Warning
}

/// A failed step's answer as the composite's end.
fn stopped(context: &Context<'_>, steps: Vec<Value>, answer: Answer) -> Exit {
    let answer = module_answer(context, answer);
    composite_exit(context, steps, answer.outcome, answer.members)
}

/// The kept build `target` names: a commit (8 hex digits or more, its kept build's prefix) or a
/// tag a kept build records; `None` unless exactly one kept build matches.
fn kept_commit(loaded: &Loaded, target: &str) -> Option<String> {
    let lower = target.to_ascii_lowercase();
    let hex = lower.len() >= 8 && lower.bytes().all(|byte| byte.is_ascii_hexdigit());
    let found = loaded
        .state
        .builds
        .iter()
        .filter(|build| {
            build.tag.as_deref() == Some(target) || (hex && build.commit.starts_with(&lower))
        })
        .map(|build| build.commit.clone())
        .collect::<BTreeSet<_>>();
    (found.len() == 1)
        .then(|| found.into_iter().next())
        .flatten()
}

/// DEPLOY-READ slice 3 (the coordinator's ruling of 12-20): whether the kept build `commit` is on
/// the disk, its folder holding the manifests of both halves. Only whether they are there: no
/// time, no size, nothing hashed; what they hold the plan verifies.
fn kept_on_disk(paths: &Paths, commit: &str) -> bool {
    let build = paths.build(commit);
    Half::TOOLS_FIRST
        .into_iter()
        .all(|half| build.join(half.dir()).join(MANIFEST_FILE).is_file())
}

/// The Runtime of the root: `Some` while one answers. A status that cannot be read is
/// `processes_unreadable` of `operation`.
fn running(
    context: &Context<'_>,
    loaded: &Loaded,
    operation: InstallLocation,
) -> Result<bool, Outcome> {
    context
        .host
        .runtime()
        .status(&loaded.state_root)
        .map(|seen| seen.is_some())
        .map_err(|cause| {
            install::refusal(operation, InstallRefusal::ProcessesUnreadable)
                .joined(CauseRelation::CausedBy, cause)
        })
}

/// `--detach`: the module's command run again without it through the watchdog's manual-run
/// method, with the same initiator ([`detached_environment`]), its output appended to
/// `install\detached-<ms>.log`; the answer is at once (`op status` follows the operation).
fn detach(context: &Context<'_>, operation: InstallLocation, words: Vec<String>) -> Exit {
    let run = || -> Result<Exit, Outcome> {
        let paths = context.paths(operation)?;
        journal::refuse_unfinished(operation, &paths)?;
        let loaded = plan::load(&paths, operation)?;
        // #503 INST-DISK: a `deploy` or `rollback` that would stop the Runtime that answers now
        // refuses a state disk below the soft line here, before it detaches; the detached run
        // judges it again in its plan.
        if matches!(
            context.host.runtime().status(&loaded.state_root),
            Ok(Some(_))
        ) {
            crate::install::state_disk::refuse_low(
                context.host,
                &loaded.config,
                &paths.config(),
                &loaded.state_root,
                operation,
            )?;
        }
        files::create_dir_all(&paths.install())?;
        let log = paths
            .install()
            .join(format!("detached-{}.log", context.host.now_unix_ms()));
        let mut arguments = vec!["--json".to_owned()];
        arguments.extend(words);
        let environment = detached_environment(context.initiator);
        let pid = context
            .host
            .detach_rescue(&arguments, &environment, &paths.root, &log)?;
        let mut members = Map::new();
        members.insert("detached".to_owned(), Value::Bool(true));
        members.insert("log".to_owned(), Value::String(files::plain(&log)));
        members.insert("next".to_owned(), json!({"status": ["op", "status"]}));
        Ok(cli_line::success(
            members,
            &install::done(operation)
                .installation_changed(false)
                .pid(pid)
                .log(&log),
        ))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// The variables a detached run of the module is started with, so that it runs as `word`
/// (contracts/lab-two-entries.md §4.2): none for the default `Lab-CLI`; the word in
/// `ACTINGCOMMAND_INITIATOR` for any other; and, Workflow #434 LAB-6S0, for `Lab-MCP` beside it
/// the marker `ACTINGCOMMAND_DETACHED_RUN=rescue`, without which a Lab process refuses `Lab-MCP`
/// in the variable. This start is the one place that sets the marker.
fn detached_environment(word: Initiator) -> Vec<(&'static str, &'static str)> {
    let mut environment = Vec::new();
    if word != Initiator::LabCli {
        environment.push((initiator::ENVIRONMENT_VARIABLE, word.as_str()));
    }
    if word == Initiator::LabMcp {
        environment.push((
            initiator::DETACHED_RUN_VARIABLE,
            initiator::DETACHED_RUN_MARK,
        ));
    }
    environment
}

/// The module's words of `name` with `params`, without `--detach`: what a detached run runs.
fn words_without_detach(name: &str, params: Params<'_>, positionals: &[&str]) -> Vec<String> {
    let mut words = name.split(' ').map(str::to_owned).collect::<Vec<_>>();
    for positional in positionals {
        if let Some(value) = text(params, positional) {
            words.push(value.to_owned());
        }
    }
    for (param, value) in params.map() {
        if param == "detach" || positionals.contains(&param.as_str()) {
            continue;
        }
        let flag = format!("--{}", param.replace('_', "-"));
        match value {
            Value::Bool(true) => words.push(flag),
            Value::String(text) => {
                words.push(flag);
                words.push(text.clone());
            }
            _ => {}
        }
    }
    words
}

/// The steps of a finished composite update or rollback, from its journal: `stop` (the hold and
/// the close), `apply` (the file steps), `start` (the start and its checks).
fn composite_steps(
    context: &Context<'_>,
    paths: &Paths,
    operation_id: &str,
    applied: &Answer,
) -> Vec<Value> {
    let Ok(operation) = Operation::load(context.host, paths, operation_id, InstallLocation::Status)
    else {
        return Vec::new();
    };
    let journal = operation.journal();
    let evidence = |kind: StepKind| {
        journal
            .steps
            .iter()
            .filter(|step| step.kind == kind && !deploy::of_rollback(&step.intent))
            .map(|step| json!({"n": step.n, "state": step.state, "evidence": step.evidence}))
            .collect::<Vec<_>>()
    };
    let file_steps = journal
        .steps
        .iter()
        .filter(|step| {
            matches!(
                step.kind,
                StepKind::LedgerVerify
                    | StepKind::StageFile
                    | StepKind::SwapFile
                    | StepKind::VerifyTree
                    | StepKind::RecordState
            )
        })
        .count();
    let member = |name: &str| applied.members.get(name).cloned().unwrap_or(Value::Null);
    let done = install::done(journal.kind.location());
    vec![
        step(
            "stop",
            &done,
            json!({"pause": evidence(StepKind::Pause), "close": evidence(StepKind::Close)}),
        ),
        step(
            "apply",
            &done,
            json!({
                "steps": file_steps,
                "from_commit": member("from_commit"),
                "to_commit": member("to_commit"),
                "replaced": member("replaced"),
                "added": member("added"),
                "verified": member("verified"),
            }),
        ),
        step(
            "start",
            &done,
            json!({"start": member("start"), "post_check": member("post_check")}),
        ),
    ]
}

/// The hold a composite's answer says it kept: its reason.
fn kept_hold(answer: &Answer) -> Option<String> {
    let hold = answer.members.get("hold")?;
    (hold.get("kept").and_then(Value::as_bool) == Some(true))
        .then(|| {
            hold.get("reason")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .flatten()
}

/// What follows a composite's apply while a Runtime ran: `alive` (the watchdog decides the new
/// Runtime alive within `install.start.ready_timeout_ms`) and, when the operation kept its hold,
/// `release` (`install release-hold` of exactly that reason). A Runtime not alive keeps the hold
/// and ends the composite `runtime_not_running`. DECOUPLE B-1 fix round 1: `noted`, the members the
/// caller's answer carries beside its steps in every end ([`gone_early`]), are in an end here too.
fn alive_and_release(
    context: &Context<'_>,
    loaded: &Loaded,
    operation: InstallLocation,
    applied: &Answer,
    noted: Map<String, Value>,
    mut steps: Vec<Value>,
) -> Result<Vec<Value>, Exit> {
    // Since 0.12.205: whether the Runtime is alive, and nothing of the scheduled task, whose query
    // may take longer than the start itself.
    let read = read_alive(
        context,
        crate::watchdog::Asked::Alive,
        Some(loaded.settings.start_ready_timeout_ms),
    );
    steps.push(step(
        "alive",
        &read.outcome,
        Value::Object(read.members.clone()),
    ));
    let reason = kept_hold(applied);
    if !read.alive {
        let refusal = install::refusal(operation, InstallRefusal::RuntimeNotRunning)
            .path(&context.location.root)
            .link(CauseRelation::Related, read.outcome);
        let mut members = noted;
        if let Some(reason) = &reason {
            // LAB-3 fix 2: the hold stays, and the answer says so (`kept: true`).
            if let Some(hold) = applied.members.get("hold") {
                members.insert("hold".to_owned(), hold.clone());
            }
            members.insert(
                "next".to_owned(),
                json!({"release_hold": ["release-hold", reason], "alive": ["alive"]}),
            );
        }
        return Err(composite_exit(context, steps, refusal, members));
    }
    if let Some(reason) = reason {
        let mut released = context.install(&[
            "release-hold".to_owned(),
            "--root".to_owned(),
            context.root_word(),
            "--reason".to_owned(),
            reason,
        ]);
        if stops(&released) {
            released.members.extend(noted);
            return Err(stopped(context, steps, released));
        }
        steps.push(answer_step(context, "release", &released));
    }
    Ok(steps)
}

/// DECOUPLE B-1 fix round 1 (the coordinator's ruling after the review): what the answer of a
/// `deploy` or `rollback` says at its top beside its steps, whichever way it ends once its checks
/// ran: the takeovers' holds that ended before their deadline while it ran, as the checks after its
/// start in `applied` name them (`takeovers_gone_early`); nothing when they name none. Since 0.12.200:
/// and the instances that start left without an emulator, since 0.12.205 the handsets without a phone
/// too ([`left_without_device`]).
fn gone_early(applied: &Answer) -> Map<String, Value> {
    let gone = applied
        .members
        .get("post_check")
        .map(postcheck::takeovers_gone_early)
        .unwrap_or_default();
    let mut noted = left_without_device(applied);
    if !gone.is_empty() {
        noted.insert(
            postcheck::TAKEOVERS_GONE_EARLY.to_owned(),
            Value::Array(gone),
        );
    }
    noted
}

/// Since 0.12.200 (`contracts/install-cli.md`, "An instance the start left without an emulator"): what
/// the answer of a composite says at its top beside its steps of the instances the start of its
/// operation `applied` left without an emulator: their aliases, as the operation's own answer names
/// them (`emulators_unresolved`); nothing when it names none. Since 0.12.205 ("A handset without a
/// phone" there) of the handsets no device is bound to alike (`unbound_handsets`).
fn left_without_device(applied: &Answer) -> Map<String, Value> {
    [postcheck::EMULATORS_UNRESOLVED, deploy::UNBOUND_HANDSETS]
        .into_iter()
        .filter_map(|member| Some((member.to_owned(), applied.members.get(member)?.clone())))
        .collect()
}

/// `deploy <tag|commit> [--dir <dir>] [--plan] [--detach]` (§7): stage (from `--dir`, its
/// `release-facts.json` when present, unless the target is kept already; without `--dir` a kept
/// build), plan (a preview while a Runtime runs), then with a Runtime running the composite update
/// (stop with hold, apply, start and its checks) followed by `alive` and the release, without one
/// the update alone. `--plan` answers the plan only; `--detach` runs it detached. The hold's reason
/// is always the module's own `lab-deploy-<ms>` (LAB-3 fix 1: the table's `--reason` is gone, as
/// §7's form has none).
fn deploy(context: &Context<'_>, params: Params<'_>) -> Exit {
    const DEPLOY: InstallLocation = InstallLocation::Deploy;
    let target = text(params, "target").unwrap_or_default().to_owned();
    let plan_only = switch(params, "plan");
    if switch(params, "detach") && !plan_only {
        return detach(
            context,
            DEPLOY,
            words_without_detach("deploy", params, &["target"]),
        );
    }
    let mut steps = Vec::new();
    let begin = || -> Result<(Paths, Loaded), Outcome> {
        let paths = context.paths(DEPLOY)?;
        let loaded = plan::load(&paths, DEPLOY)?;
        Ok((paths, loaded))
    };
    let (paths, loaded) = match begin() {
        Ok(found) => found,
        Err(outcome) => return cli_line::failure(&outcome, None),
    };
    // 1. stage. DEPLOY-READ slice 3 (0.12.183, the coordinator's ruling of 12-20): a target kept
    // already, by the one match the form without `--dir` makes, and whose kept folder holds both
    // manifests ([`kept_on_disk`]), is staged as that form stages it, and `--dir` is not read (the
    // step says so, `dir_read` false): the plan verifies the kept build whole, under the writer
    // lock again, and refuses it broken. A broken archive in `--dir` is then reported by no one,
    // since it is not what is installed. A target not kept, or whose folder or manifests are gone,
    // is staged from `--dir` as before.
    let kept = kept_commit(&loaded, &target);
    let commit = match text(params, "dir") {
        Some(dir)
            if !plan_only
                && !kept
                    .as_deref()
                    .is_some_and(|commit| kept_on_disk(&paths, commit)) =>
        {
            let mut words = vec![
                "release".to_owned(),
                "stage".to_owned(),
                "--root".to_owned(),
                context.root_word(),
                "--dir".to_owned(),
                dir.to_owned(),
            ];
            let facts = Path::new(dir).join(RELEASE_FACTS);
            if facts.is_file() {
                words.push("--facts".to_owned());
                words.push(facts.to_string_lossy().into_owned());
            }
            let lower = target.to_ascii_lowercase();
            if files::is_commit(&lower)
                || (lower.len() >= 8 && lower.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                words.push("--expect-commit".to_owned());
                words.push(lower);
            } else {
                words.push("--expect-tag".to_owned());
                words.push(target.clone());
            }
            let staged = context.install(&words);
            if stops(&staged) {
                return stopped(context, steps, staged);
            }
            let commit = staged
                .outcome
                .value("commit_sha")
                .and_then(Value::as_str)
                .map(str::to_owned);
            steps.push(step(
                "stage",
                &staged.outcome,
                Value::Object(staged.members.clone()),
            ));
            commit
        }
        dir => {
            let mut members = json!({"kept": kept});
            if dir.is_some() && !plan_only {
                members["dir_read"] = Value::Bool(false);
            }
            steps.push(step(
                "stage",
                &install::done(InstallLocation::ReleaseStage).installation_changed(false),
                members,
            ));
            kept
        }
    };
    let Some(commit) = commit else {
        let refusal = install::refusal(DEPLOY, InstallRefusal::BuildNotKept).path(paths.builds());
        return composite_exit(context, steps, refusal, Map::new());
    };
    // 2. plan.
    let live = match running(context, &loaded, DEPLOY) {
        Ok(live) => live,
        Err(outcome) => return composite_exit(context, steps, outcome, Map::new()),
    };
    let mut plan_words = vec![
        "update".to_owned(),
        "plan".to_owned(),
        "--root".to_owned(),
        context.root_word(),
        "--build".to_owned(),
        commit.clone(),
    ];
    if live {
        plan_words.push("--preview".to_owned());
    }
    let planned = context.install(&plan_words);
    if stops(&planned) {
        return stopped(context, steps, planned);
    }
    let plan_id = planned
        .members
        .get("plan_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_default();
    steps.push(step(
        "plan",
        &planned.outcome,
        Value::Object(planned.members.clone()),
    ));
    if plan_only {
        let done = install::done(DEPLOY)
            .commit_sha(commit)
            .plan_id(plan_id)
            .installation_changed(false);
        return composite_exit(context, steps, done, Map::new());
    }
    applied_composite(
        context, &paths, &loaded, DEPLOY, "--build", &commit, &plan_id, live, steps,
    )
}

/// The release-facts file `deploy` reads from its `--dir` when present (the download writes it
/// there, outside the Lab).
const RELEASE_FACTS: &str = "release-facts.json";

/// The apply of `deploy` or `rollback` (`kind_flag` `--build` or `--to`) with the plan `plan_id`:
/// with a Runtime running the composite (stop with hold, apply, start), then `alive` and the
/// release; without one the plain apply. The steps and the top outcome.
#[allow(clippy::too_many_arguments)]
fn applied_composite(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    operation: InstallLocation,
    kind_flag: &str,
    commit: &str,
    plan_id: &str,
    live: bool,
    mut steps: Vec<Value>,
) -> Exit {
    let verb = if kind_flag == "--to" {
        "rollback"
    } else {
        "update"
    };
    let mut words = vec![
        verb.to_owned(),
        "apply".to_owned(),
        "--root".to_owned(),
        context.root_word(),
        kind_flag.to_owned(),
        commit.to_owned(),
        "--plan".to_owned(),
        plan_id.to_owned(),
    ];
    if live {
        let reason = match hold_reason(
            context,
            if kind_flag == "--to" {
                "rollback"
            } else {
                "deploy"
            },
        ) {
            Ok(reason) => reason,
            Err(outcome) => return composite_exit(context, steps, outcome, Map::new()),
        };
        words.extend([
            "--stop".to_owned(),
            "--hold".to_owned(),
            reason.as_str().to_owned(),
            "--start".to_owned(),
        ]);
    }
    let mut applied = context.install(&words);
    let noted = gone_early(&applied);
    if stops(&applied) {
        let operation_id = applied
            .outcome
            .value("install_operation_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(operation_id) = operation_id {
            steps.extend(composite_steps(context, paths, &operation_id, &applied));
        }
        applied.members.extend(noted);
        return stopped(context, steps, applied);
    }
    let operation_id = applied
        .members
        .get("operation_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_default();
    if live {
        steps.extend(composite_steps(context, paths, &operation_id, &applied));
        steps = match alive_and_release(context, loaded, operation, &applied, noted.clone(), steps)
        {
            Ok(steps) => steps,
            Err(exit) => return exit,
        };
    } else {
        steps.push(answer_step(context, "apply", &applied));
    }
    let done = install::done(operation)
        .commit_sha(commit.to_owned())
        .install_operation_id(operation_id)
        .installation_changed(true)
        .link(CauseRelation::Related, applied.outcome);
    let done = noting_unbound(done, operation, &noted);
    let mut members = noted;
    members.insert("runtime_running".to_owned(), Value::Bool(live));
    composite_exit(context, steps, done, members)
}

/// `rollback [--to <tag|commit>] [--plan] [--detach]`: to the build the live one replaced unless
/// `--to` names a kept build; the gate in its plan; with a Runtime running the composite
/// rollback, `alive` and the release, without one the plain rollback.
fn rollback(context: &Context<'_>, params: Params<'_>) -> Exit {
    const ROLLBACK: InstallLocation = InstallLocation::RollbackApply;
    let plan_only = switch(params, "plan");
    if switch(params, "detach") && !plan_only {
        return detach(
            context,
            ROLLBACK,
            words_without_detach("rollback", params, &[]),
        );
    }
    let begin = || -> Result<(Paths, Loaded), Outcome> {
        let paths = context.paths(ROLLBACK)?;
        let loaded = plan::load(&paths, ROLLBACK)?;
        Ok((paths, loaded))
    };
    let (paths, loaded) = match begin() {
        Ok(found) => found,
        Err(outcome) => return cli_line::failure(&outcome, None),
    };
    let to = match text(params, "to") {
        Some(target) => kept_commit(&loaded, target),
        None => replaced_build(context, &paths, &loaded),
    };
    let Some(commit) = to else {
        let refusal = install::refusal(ROLLBACK, InstallRefusal::BuildNotKept).path(paths.builds());
        return composite_exit(context, Vec::new(), refusal, Map::new());
    };
    let live = match running(context, &loaded, ROLLBACK) {
        Ok(live) => live,
        Err(outcome) => return cli_line::failure(&outcome, None),
    };
    let mut plan_words = vec![
        "rollback".to_owned(),
        "plan".to_owned(),
        "--root".to_owned(),
        context.root_word(),
        "--to".to_owned(),
        commit.clone(),
    ];
    if live {
        plan_words.push("--preview".to_owned());
    }
    let planned = context.install(&plan_words);
    let mut steps = Vec::new();
    if stops(&planned) {
        return stopped(context, steps, planned);
    }
    let plan_id = planned
        .members
        .get("plan_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_default();
    steps.push(step(
        "plan",
        &planned.outcome,
        Value::Object(planned.members.clone()),
    ));
    if plan_only {
        let done = install::done(InstallLocation::RollbackPlan)
            .commit_sha(commit)
            .plan_id(plan_id)
            .installation_changed(false);
        return composite_exit(context, steps, done, Map::new());
    }
    applied_composite(
        context, &paths, &loaded, ROLLBACK, "--to", &commit, &plan_id, live, steps,
    )
}

/// The build the live one replaced: the previous live build of the operation that installed it.
fn replaced_build(context: &Context<'_>, paths: &Paths, loaded: &Loaded) -> Option<String> {
    let operation_id = loaded.state.live.as_ref()?.operation_id.clone()?;
    let operation = Operation::load(
        context.host,
        paths,
        &operation_id,
        InstallLocation::RollbackPlan,
    )
    .ok()?;
    operation.journal().previous.live.clone()
}

/// `config replace <file> [--sha <sha256>]` and `config restore <backup> [--sha <sha256>]`
/// (Workflow #434 LAB-5B1c: the second row declares `sha`, which this code read for it before).
fn config_swap(context: &Context<'_>, params: Params<'_>, restore: bool) -> Exit {
    let command = if restore {
        InstallLocation::ConfigRestore
    } else {
        InstallLocation::ConfigReplace
    };
    let file = text(params, if restore { "backup" } else { "file" })
        .map(PathBuf::from)
        .unwrap_or_default();
    let sha = text(params, "sha");
    let run = || -> Result<Exit, Outcome> {
        let paths = context.paths(command)?;
        journal::refuse_unfinished(command, &paths)?;
        let loaded = plan::load(&paths, command)?;
        commit(
            context,
            &paths,
            &loaded,
            &Commit {
                command,
                file: &file,
                sha,
                word: if restore { "restore" } else { "config" },
                adding: None,
            },
        )
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// What a commit puts in place: the file (and its expected SHA-256), as the command `command`
/// whose hold's reason is `lab-<word>-<ms>`; for `instance add` (Workflow #421 INST-5) also what
/// it adds.
struct Commit<'a> {
    command: InstallLocation,
    file: &'a Path,
    sha: Option<&'a str>,
    word: &'static str,
    adding: Option<&'a Adding>,
}

/// Workflow #421 INST-5: what `instance add` commits beyond a file: its candidate is already the
/// swap's part (`part`, a file name in the root), and what it added (Workflow #453 S3: whether the
/// candidate was composed while no Runtime answered, `cold`, its entry starting paused). Workflow
/// #479 INST-H: and `instance device`'s: the journal's input and the answer's member that record it
/// (`instance_add` and `added`, or `instance_device` and `changed`), the instance and its game, the
/// reason it is paused with after the start, whether the Runtime registers it already (then the
/// hold's own pause of it is handed over to that reason, [`pause_own`]), and the private binding
/// file put in place with the configuration. Workflow #513 B1-2: `hot`, the candidate was composed
/// for a running Runtime that applies an added instance (its entry starting paused too): the dry
/// run picks the path ([`commit`]). Since 0.12.201: `moved`, what `instance device` says and records
/// beyond that ([`Moved`]); none for `instance add`.
struct Adding {
    part: String,
    command: InstallLocation,
    input: &'static str,
    member: &'static str,
    record: Value,
    alias: String,
    game: String,
    cold: bool,
    hot: bool,
    reason: SchedulingPauseReason,
    registered: bool,
    binding: Option<BindingChange>,
    moved: Option<Moved>,
    /// Workflow #453 P3: what the answers that carry `record` note beside their outcome
    /// (`instance_add::Added::notes`); none for `instance device`.
    notes: Vec<Outcome>,
    /// Workflow #453 P3 fix round 1: the packages the command took by itself, of which the answer speaks
    /// when one of them is why the Runtime restarts or the candidate is refused
    /// (`instance_add::DEFAULT_PACKAGE`); none with `--like` and for `instance device`.
    default_packages: Option<instance_add::DefaultPackages>,
}

/// Since 0.12.201: what an `instance device` has beyond the [`Adding`] of its restart path: the record its
/// journal has without a restart, whether a handset drove the instance and one drives it now, and the
/// answer's member that names what of the entry was left as it is (none when there is nothing).
struct Moved {
    record: Value,
    between_handsets: bool,
    hot_only: bool,
    kept: Option<Value>,
}

/// Since 0.12.201: the member of `instance device`'s answer that says which path it took: whether the
/// Runtime was stopped and started for the change.
const RUNTIME_RESTARTED: &str = "runtime_restarted";

/// Workflow #479 INST-H: the change of the private binding file a commit makes with the
/// configuration.
enum BindingChange {
    /// The iOS handset `alias` of the candidate bound by its phone's key, listed under the salt
    /// (none: the installation's own secret); the file is swapped in after the configuration.
    /// Workflow #479 INST-HA: or the Android handset, bound by its adb row's key. Workflow #513
    /// B1-H2: on the hot path ([`hot`]) the file is swapped in before the configuration.
    Bind(instance_add::HandsetAsked),
    /// The row of `alias` taken out; the file is swapped in before the configuration.
    Unbind,
}

impl Adding {
    /// What `instance add` composed, staged as `part`; Workflow #513 B1-2: `hot` for a running
    /// Runtime that applies an added instance.
    fn added(part: String, added: &instance_add::Added, hot: bool) -> Self {
        let binding = match &added.asked.device {
            instance_add::DeviceAsked::Handset(handset) => {
                Some(BindingChange::Bind(handset.clone()))
            }
            instance_add::DeviceAsked::Emulator(_) => None,
        };
        Self {
            part,
            command: instance_add::ADD,
            input: config_swap::ADDED_INPUT,
            member: "added",
            record: added.value(),
            alias: added.asked.alias.clone(),
            game: added.asked.game.clone(),
            cold: added.start_paused && !hot,
            hot,
            reason: added.pause_reason.clone(),
            registered: false,
            binding,
            moved: None,
            notes: added.notes(),
            default_packages: added.default_packages.clone(),
        }
    }

    /// Workflow #479 INST-H: what `instance device` composed, staged as `part`. Since 0.12.201 its path
    /// without a restart is asked by [`commit`] of its own, `hot` being `instance add`'s.
    fn changed(part: String, changed: &instance_device::Changed, hot_only: bool) -> Self {
        let binding = match &changed.asked.change {
            instance_device::Change::To(instance_add::DeviceAsked::Handset(handset)) => {
                BindingChange::Bind(handset.clone())
            }
            instance_device::Change::To(instance_add::DeviceAsked::Emulator(_))
            | instance_device::Change::Restore => BindingChange::Unbind,
        };
        Self {
            part,
            command: instance_device::DEVICE,
            input: config_swap::DEVICE_INPUT,
            member: "changed",
            record: changed.value(),
            alias: changed.asked.alias.clone(),
            game: changed.game.clone(),
            cold: false,
            hot: false,
            reason: changed.pause_reason.clone(),
            registered: true,
            binding: Some(binding),
            moved: Some(Moved {
                record: changed.moved_value(),
                between_handsets: changed.between_handsets(),
                hot_only,
                kept: (!changed.screen_kept.is_empty())
                    .then(|| instance_device::kept_answer(&json!(changed.screen_kept))),
            }),
            notes: Vec::new(),
            default_packages: None,
        }
    }

    /// The step of its own pause after the start, and the `next` form's name when it fails:
    /// `pause_added`, or (Workflow #479 INST-H) `pause_changed`.
    fn pause_step(&self) -> &'static str {
        if self.registered {
            "pause_changed"
        } else {
            "pause_added"
        }
    }
}

/// Workflow #479 INST-H: the private binding file of the candidate `file` staged for `adding`, under
/// the writer lock and before check-config: the iOS handset bound by `devices`' rules
/// (`devices::stage_ios_binding`, the install root's `acib` and adb run through the host), or its
/// row taken out (`devices::stage_unbinding`; nothing when the file holds none). Its refusals are
/// `devices bind`'s; nothing live is written. Workflow #479 INST-HA: an Android handset bound by
/// the same rules (`devices::stage_android_binding`).
fn stage_binding(
    context: &Context<'_>,
    paths: &Paths,
    file: &Path,
    adding: &Adding,
) -> Result<Option<devices::StagedBindings>, Outcome> {
    let host = context.host;
    let ms = host.now_unix_ms();
    match &adding.binding {
        None => Ok(None),
        Some(BindingChange::Bind(handset)) => {
            let salt = handset.salt()?;
            // No part when the file binds the alias to that phone already, but its version matters.
            let staged = match &handset.system {
                instance_add::HandsetSystem::Ios => devices::stage_ios_binding(
                    &devices::IosBinding {
                        config: file,
                        install_root: &paths.root,
                        alias: &adding.alias,
                        device_key: &handset.device_key,
                        salt: salt.as_ref(),
                        acib: &|program: &Path, call: &devices::AcibCall| {
                            host.run_acib(program, call)
                        },
                        adb: &|program: &Path, server_port: u16| host.run_adb(program, server_port),
                    },
                    ms,
                )?,
                // Workflow #479 INST-HA: an Android handset by the key of its adb row, by `devices
                // bind`'s rules for an Android handset.
                instance_add::HandsetSystem::Android(_) => devices::stage_android_binding(
                    &devices::AndroidBinding {
                        config: file,
                        install_root: &paths.root,
                        alias: &adding.alias,
                        device_key: &handset.device_key,
                        salt: salt.as_ref(),
                        acib: &|program: &Path, call: &devices::AcibCall| {
                            host.run_acib(program, call)
                        },
                        adb: &|program: &Path, server_port: u16| host.run_adb(program, server_port),
                    },
                    ms,
                )?,
            };
            Ok(Some(staged))
        }
        Some(BindingChange::Unbind) => devices::stage_unbinding(file, &adding.alias, ms).map(Some),
    }
}

/// Workflow #479 INST-H: the swap of the binding file `staged`, before the configuration's when
/// `first`; fix round 1: held to the file as it was read when it was staged (`read_sha256`).
fn bindings_swap(
    staged: devices::StagedBindings,
    first: bool,
) -> Option<config_swap::BindingsSwap> {
    Some(config_swap::BindingsSwap {
        live: staged.live,
        part: staged.part?,
        read_sha256: staged.read_sha256,
        first,
    })
}

/// The commit of `config replace`, `config restore` and `instance add`: the file checked with the
/// live build's check-config before anything changes; then, while a Runtime runs, the hold, the
/// close, the swap with the replaced file kept, the start and its checks (one `config_replace`
/// operation), `alive` and the release; without one the swap alone. Workflow #453 S3 (rulings 1
/// and 2 on board #453): without one, under the writer lock and before the operation opens, the
/// update path's stopped rule (`install::launch::refuse_running`: an actingd under the root
/// `runtime_running`, the state root's owner lock held `owner_lock_held`, a probe that cannot
/// decide `processes_unreadable`), so no file is swapped under a Runtime that is starting.
/// `instance add`'s candidate for a running Runtime needs one (it is refused `runtime_not_running`
/// before anything changes, as before) and pauses the added instance after the start, before
/// `alive` ([`pause_own`]); its candidate composed while none answered (`start_paused`) is
/// committed by the swap alone, judged by the stopped rule whatever answers now, and pauses
/// nothing: the next start does. Workflow #421 INST-5b: the hold's pause step of `instance add`
/// also sets one global pause of its own (unless one is in effect), kept across the restart and
/// on every failure, which only the release, after the added instance's pause, hands back with the
/// hold's other pauses. Workflow #479 INST-H: a commit with a private binding file to put in place
/// (`instance add --handset`, `instance device`) takes the writer lock first, stages the binding
/// file's part under it ([`stage_binding`]) and has check-config judge the candidate with that part
/// (`--device-bindings`), before anything live changes; the one operation then swaps both files,
/// in the order the change asks ([`config_swap::BindingsSwap`]), and the instance's own pause comes
/// after the start ([`pause_own`]). Workflow #513 B1-2: a candidate `instance add` composed for a
/// running Runtime that applies an added instance is asked of it after check-config (its dry run):
/// the hot path ([`hot`]) with no hold, close or start, or the path above with that candidate
/// (fix round 1, ruling 33: its entry starts paused, so the new Runtime holds the instance at its
/// start and the step `pause_added` finds it paused). Fix round 1 (ruling 34): under the writer
/// lock, `instance add`'s candidate is committed only onto the live file it was composed from,
/// else `config_base_changed` before anything is held or swapped. Workflow #513 B1-H2 (the
/// coordinator's rulings of 12-05, 42, 51 and 53): an Android handset's candidate takes the same
/// dry run; the hot path gets the writer lock taken for its binding file and the binding file's
/// part ([`HotInputs`]), and on its way back to the restart path that same pair of parts is
/// committed here, in this path's order (the configuration first). Workflow #513 B1-4: the file of
/// `config replace` and `config restore` is asked of such a Runtime too, staged as the part of the
/// swap (`install::instance_change::dry_run_replace`): one instance's entry changed takes the hot
/// path ([`hot_change`]), everything else, an apply refused `unsupported_change` with the file put
/// back too, the path above with that part. Hot slice 5 (`contracts/install-cli.md`, "The applications
/// of one phone"): a file of theirs without a handset whose row of the private binding file stands
/// beside another handset's of the same phone, which no start of that file takes
/// (`devices::rows_left_beside`), has those rows taken out in the same operation, as `instance device`
/// takes one out; before, check-config refused every such file. The path a removal that needs a restart
/// names is this one. Fix round 1: the answer names those rows' aliases (`unbound`); and an addition that
/// gives an application of the phone its group, which only a restart takes, is refused before anything is
/// held while somebody has that phone (`install::instance_change::phone_in_use`), `waiting_for` saying
/// who and until when. Since 0.12.201: `instance device`'s candidate takes the dry run of a Runtime that
/// answers devices (`install::instance_change::dry_run_device`) and, where it is taken, the path without a
/// restart ([`hot_device`]); the answer says which path it was (`runtime_restarted`) and what of the entry
/// was left as it is (`kept_members`).
fn commit(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    commit: &Commit<'_>,
) -> Result<Exit, Outcome> {
    let command = commit.command;
    // Hot slice 5: the rows no start of the file takes. A file this cannot read has none here:
    // check-config, or the read before it, says what is wrong with it.
    let left = match commit.adding {
        Some(_) => Vec::new(),
        None => devices::rows_left_beside(commit.file).unwrap_or_default(),
    };
    // Workflow #479 INST-H: with a binding file to change, the writer lock first: the file's part
    // is written under it and checked with the configuration.
    let changes_binding =
        !left.is_empty() || commit.adding.is_some_and(|adding| adding.binding.is_some());
    let early_lock = if changes_binding {
        let lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, command)?;
        journal::refuse_unfinished(command, paths)?;
        Some(lock)
    } else {
        None
    };
    let binding_writer = if changes_binding {
        let root = locate::configured_state_root(commit.file)?;
        let writer = devices::binding_writer(&root)?;
        if !left.is_empty() && devices::rows_left_beside(commit.file)? != left {
            return Err(install::refusal(command, InstallRefusal::BindingsChanged));
        }
        Some(writer)
    } else {
        None
    };
    let binding = match commit.adding {
        Some(adding) => stage_binding(context, paths, commit.file, adding)?,
        None if left.is_empty() => None,
        None => Some(devices::stage_unbinding_all(
            commit.file,
            &left,
            context.host.now_unix_ms(),
        )?),
    };
    if let (Some(writer), Some(staged)) = (&binding_writer, &binding) {
        config_swap::guarded_destination(writer, &staged.live, command)?;
    }
    // A move that needs no write still depends on the exact binding read by the staging
    // decision. Keep only its digest (null for absence) in the existing operation input.
    let fixed = binding
        .as_ref()
        .filter(|read| {
            read.part.is_none() && commit.adding.is_some_and(|adding| adding.moved.is_some())
        })
        .map(|read| json!(read.read_sha256));
    let recorded = |record: &Value| {
        let mut record = record.clone();
        if let Some(fixed) = &fixed {
            record[config_swap::FIXED_BINDINGS] = fixed.clone();
        }
        record
    };
    let unbinding = commit
        .adding
        .is_none_or(|adding| matches!(adding.binding, Some(BindingChange::Unbind)));
    let bindings = binding.and_then(|read| bindings_swap(read, unbinding));
    let part = bindings.as_ref().map(|swap| swap.part.as_path());
    let judged = config_swap::candidate(
        context.host,
        paths,
        loaded,
        command,
        commit.file,
        commit.sha,
        part,
    );
    let candidate = match judged {
        Ok(candidate) => candidate,
        // Workflow #453 P3 fix round 1: refused for the recognition package the command took by itself,
        // the answer says that nobody named it and what to do.
        Err(refusal) => {
            let said = commit.adding.and_then(|adding| {
                let packages = adding.default_packages.as_ref()?;
                packages.refused_by_check(&adding.alias, &refusal)
            });
            let Some(said) = said else {
                return Err(refusal);
            };
            let mut members = Map::new();
            members.insert(instance_add::DEFAULT_PACKAGE.to_owned(), said);
            return Ok(composite_exit(context, Vec::new(), refusal, members));
        }
    };
    let mut checked = json!({"file": files::plain(&candidate.path), "sha256": candidate.sha256});
    // Since 0.12.205: check-config passes a file with a handset bound to nothing and notes it; the
    // step says so. As above, a file this cannot read has none: check-config has just read both.
    let unbound = devices::unbound_handsets(commit.file, part).unwrap_or_default();
    if !unbound.is_empty() {
        checked[deploy::UNBOUND_HANDSETS] = json!(unbound);
    }
    if let Some(swap) = &bindings {
        checked["device_bindings"] = json!(files::plain(&swap.part));
    }
    // Hot slice 5 fix round 1: whose rows go with the file, said from here on.
    if !left.is_empty() {
        checked[config_swap::UNBOUND_INPUT] = json!(left);
    }
    let mut steps = vec![step(
        "check_config",
        &install::done(InstallLocation::CheckConfig),
        checked,
    )];
    if let Some(fixed) = &fixed {
        config_swap::binding_version(&loaded.state_root, Some(fixed), command)?;
    }
    // Since 0.12.205 (`contracts/install-cli.md`, "A handset"): check-config no longer refuses the
    // handset this command adds or makes when nothing binds it, so the command does.
    if let Some(adding) = commit.adding
        && matches!(adding.binding, Some(BindingChange::Bind(_)))
    {
        instance_add::require_binding(command, &adding.alias, commit.file, part)?;
    }
    if candidate.sha256 == candidate.live_sha256 && bindings.is_none() {
        let done = install::done(command).installation_changed(false);
        let mut members = Map::new();
        members.insert("unchanged".to_owned(), Value::Bool(true));
        // Since 0.12.205: no operation says it here, and the file the caller gave whole still has them.
        if commit.adding.is_none() && !unbound.is_empty() {
            members.insert(deploy::UNBOUND_HANDSETS.to_owned(), json!(unbound));
        }
        let done = noting_unbound(done, command, &members);
        return Ok(composite_exit(context, steps, done, members));
    }
    // Workflow #513 B1-2 (rulings 27 and 28): a candidate composed for a Runtime that applies an
    // added instance is first judged by its dry run: the one instance added takes the hot path
    // ([`hot`]), a problem the restart path answers (fix round 1: or a Runtime that does not know
    // the request) the restart below with the same candidate, and any other refusal refuses the
    // command here (`install::instance_change::dry_run`). An apply refused `unsupported_change`
    // after the swap, its file put back, comes back to the restart too (fix round 1, ruling 34).
    if let Some(adding) = commit.adding.filter(|adding| adding.hot) {
        match instance_change::dry_run(
            context.host,
            loaded,
            &candidate,
            &adding.part,
            &adding.record,
            InstanceChangeKind::Add,
            command,
        )? {
            instance_change::DryRun::Applies(change) => {
                steps.push(step("dry_run", &install::done(command), json!(change)));
                // Workflow #513 B1-H2 (ruling 53): the writer lock taken for the binding file is
                // the hot path's; it takes none of its own then.
                let inputs = HotInputs {
                    candidate: &candidate,
                    bindings: bindings.as_ref(),
                    held: early_lock.as_ref(),
                };
                if let Some(exit) = hot(context, paths, loaded, adding, &inputs, &mut steps)? {
                    return Ok(exit);
                }
            }
            instance_change::DryRun::Restart(refused) => {
                let mut result = instance_change::restart_result(&refused);
                // Workflow #453 P3 fix round 1: the restart is for the recognition package the command
                // took by itself, the first this Runtime would use: said beside the keys.
                let packages = adding.default_packages.as_ref();
                if let Some(said) =
                    packages.and_then(|packages| packages.first_in_use(&refused, false))
                {
                    result[instance_add::DEFAULT_PACKAGE] = said;
                }
                steps.push(step("dry_run", &refused, result));
            }
        }
    }
    // Since 0.12.201 (`contracts/install-cli.md`, "Between an emulator and a handset without a restart"):
    // `instance device`'s candidate is asked of the Runtime too. One that takes it applies it
    // ([`hot_device`]); every other answer requires a restart, forbidden by --hot-only. An
    // application moved from one phone to another is not asked: the dry run reads the binding file as it
    // stands, so it would judge the phone before.
    let moving = commit
        .adding
        .and_then(|adding| Some((adding, adding.moved.as_ref()?)));
    let asked = moving.filter(|(_, moved)| !(moved.between_handsets && bindings.is_some()));
    if let Some((adding, moved)) = asked
        && let Some(judged) = instance_change::dry_run_device(
            context.host,
            paths,
            loaded,
            &candidate,
            &adding.part,
            &adding.record,
        )
    {
        match judged {
            instance_change::ReplaceDryRun::Applies(change) => {
                steps.push(step("dry_run", &install::done(command), json!(change)));
                let inputs = HotInputs {
                    candidate: &candidate,
                    bindings: bindings.as_ref(),
                    held: early_lock.as_ref(),
                };
                if let Some(exit) = hot_device(
                    context,
                    paths,
                    loaded,
                    adding,
                    recorded(&moved.record),
                    &inputs,
                    &mut steps,
                )? {
                    return Ok(exit);
                }
            }
            instance_change::ReplaceDryRun::Restart(outcome, result) => {
                if moved.hot_only {
                    // A successful answer naming a different change is not permission to pause.
                    let cause = outcome
                        .unwrap_or_else(|| Outcome::new(ClientCode::RuntimeResultUnexpected));
                    steps.push(step("dry_run", &cause, result));
                    let refusal = install::refusal(command, InstallRefusal::ConfigRefusedByTarget)
                        .path(&candidate.path)
                        .joined(CauseRelation::CausedBy, cause);
                    return Ok(composite_exit(context, steps, refusal, Map::new()));
                }
                let outcome = outcome.unwrap_or_else(|| install::done(command));
                steps.push(step("dry_run", &outcome, result));
            }
        }
    } else if let Some((adding, moved)) = moving
        && moved.hot_only
    {
        // No dry run: a different phone's binding, or no declared support for this request.
        let mut members = Map::new();
        let refusal = if asked.is_none() {
            install::refusal(command, InstallRefusal::ConfigRefusedByTarget)
                .alias(adding.alias.clone())
                .config_key(DEVICE_BINDING_MEMBER)
        } else {
            members.insert(
                "edges".to_owned(),
                json!([instance_change::apply_edge_at(
                    paths,
                    instance_change::DEVICE_REVISION
                )]),
            );
            install::refusal(command, InstallRefusal::InterfaceEdge).count(1_u32)
        };
        return Ok(composite_exit(context, steps, refusal, members));
    }
    // Workflow #513 B1-4: the file of `config replace` or `config restore`, staged beside the live one
    // for its dry run. A Runtime that declares less is not asked, and one not running has nothing to
    // apply.
    let mut staged_part = None;
    if commit.adding.is_none()
        && instance_change::applies(paths)
        && running(context, loaded, command)?
    {
        let part = instance_add::stage(context.host, paths, &files::read_all(&candidate.path)?)?;
        match instance_change::dry_run_replace(context.host, loaded, &candidate, &part) {
            // Hot slice 5: with a binding file to change too, the file is no one entry's change. Since
            // 0.12.201: nor is one that changes which device drives the instance, which `instance device`
            // alone applies without a restart: here the hold would end with the change.
            instance_change::ReplaceDryRun::Applies(change)
                if bindings.is_some() || instance_change::names_the_device(&change) =>
            {
                steps.push(step("dry_run", &install::done(command), json!(change)));
            }
            instance_change::ReplaceDryRun::Applies(change) => {
                steps.push(step("dry_run", &install::done(command), json!(change)));
                let inputs = HotChange {
                    candidate: &candidate,
                    part: &part,
                    change: &change,
                };
                if let Some(exit) = hot_change(context, paths, loaded, commit, &inputs, &mut steps)?
                {
                    return Ok(exit);
                }
            }
            instance_change::ReplaceDryRun::Restart(outcome, result) => {
                let outcome = outcome.unwrap_or_else(|| install::done(command));
                steps.push(step("dry_run", &outcome, result));
            }
        }
        staged_part = Some(part);
    }
    // Hot slice 5: a binding file is swapped beside a staged configuration, so with one to change the
    // file is staged here when no dry run staged it.
    if bindings.is_some() && commit.adding.is_none() && staged_part.is_none() {
        let bytes = files::read_all(&candidate.path)?;
        staged_part = Some(instance_add::stage(context.host, paths, &bytes)?);
    }
    let _lock = match early_lock {
        Some(lock) => lock,
        None => {
            let lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, command)?;
            journal::refuse_unfinished(command, paths)?;
            lock
        }
    };
    // Workflow #513 B1-2 fix round 1 (the coordinator's ruling 34): `instance add`'s candidate is
    // committed only onto the live file it was composed from, on every path.
    if command == instance_add::ADD
        && let Err(refusal) = config_swap::base_unchanged(paths, &candidate, command)
    {
        return Ok(composite_exit(context, steps, refusal, Map::new()));
    }
    // Workflow #453 S3: a candidate whose new entry starts paused was composed while no Runtime
    // answered; it is committed on that path whatever answers now, and the stopped rule below
    // refuses a Runtime that came up since. Workflow #513 B1-2: one composed for a running Runtime
    // that applies an added instance starts paused too and is not cold.
    let starting_paused = commit.adding.is_some_and(|adding| adding.cold);
    let live = !starting_paused && running(context, loaded, command)?;
    // INST-5: the instance a candidate for a running Runtime adds is paused on the Runtime that
    // starts with it; with none running that candidate is not committed (its next start would run
    // the instance unpaused).
    if commit.adding.is_some() && !starting_paused && !live {
        return Err(
            install::refusal(command, InstallRefusal::RuntimeNotRunning).path(&loaded.state_root)
        );
    }
    // Workflow #453 S3 (rulings 1 and 2): with no Runtime answering, the update path's stopped
    // rule, under the writer lock and before the operation opens (a status read alone does not see
    // a Runtime that is starting).
    if !live {
        crate::install::launch::refuse_running(context.host, paths, &loaded.state_root, command)?;
    }
    let begun = if live {
        // Workflow #515 CATALOG-PREFLIGHT (`contracts/install-cli.md`, the composites;
        // `contracts/standard-pack-schedule.md`, "A composition refused as a whole"): a file
        // whose composition of the scheduler workbench's rules check-config found
        // refused as a whole would start a Runtime that keeps the rules it has and never takes the
        // file's: refused `config_refused_by_target`, that refusal its cause, before anything is
        // held, paused, closed, swapped or journalled. A file that composes passes whatever the
        // running Runtime's composition is; fix round 1 (the coordinator's ruling): so does one
        // refused as a whole while the live file's composition is refused too and the file binds
        // no instance more (`config_swap::whole_refusal`).
        if let Some(refusal) =
            config_swap::whole_refusal(context.host, paths, loaded, &candidate, command)
        {
            return Ok(composite_exit(context, steps, refusal, Map::new()));
        }
        // #503 INST-DISK: this path stops the Runtime and starts it again, so the state disk is held
        // to the soft line first: a refusal holds, pauses, closes, swaps and journals nothing.
        if let Err(refusal) = crate::install::state_disk::refuse_low(
            context.host,
            &loaded.config,
            &paths.config(),
            &loaded.state_root,
            command,
        ) {
            return Ok(composite_exit(context, steps, refusal, Map::new()));
        }
        // INST-5b: `instance add`'s hold also sets one global pause of its own before the close,
        // so that the new instance is held from the new Runtime's start on.
        let hold = HoldInputs {
            reason: hold_reason(context, commit.word)?,
            known: std::collections::BTreeMap::new(),
            only: None,
            global: commit.adding.is_some(),
        };
        // PAUSE-EXPIRY fix round 2: the commit restarts the Runtime anyway, so another party's
        // pause with a deadline is borrowed (`Borrow`), never released by the hold; a deadline not
        // yet come is restored with it at the start.
        match deploy::hold_start(
            context.host,
            paths,
            loaded,
            command,
            &hold,
            true,
            &[],
            context.face(),
            DeadlinePauses::Borrow,
        )? {
            Ok(begun) => {
                // Hot slice 5 fix round 1 (the coordinator's ruling): the restart an application that ran
                // alone on its phone needs to be given its group is not taken while somebody has that
                // phone, by the status the hold itself was judged by: nothing is recorded, paused or
                // swapped yet. Before the slice such an addition was refused outright.
                if let Some(adding) = commit.adding {
                    let config = files::read_json::<Value>(&candidate.path)?;
                    let own = &begun.hold.reason;
                    if let Some(refusal) = instance_change::phone_in_use(
                        &adding.record,
                        &config,
                        &begun.seen,
                        own,
                        command,
                    ) {
                        let mut members = Map::new();
                        let again = instance_change::added_again(&adding.record);
                        instance_change::waits_for(&mut members, &refusal, Some(again));
                        return Ok(composite_exit(context, steps, refusal, members));
                    }
                }
                Some(begun)
            }
            Err(answer) => return Ok(stopped(context, steps, answer)),
        }
    } else {
        None
    };
    // Workflow #479 INST-H fix round 1: the live binding file must still be the version its part
    // was staged against; another hand's change refuses before the operation opens.
    if let Some(swap) = &bindings {
        config_swap::bindings_as_staged(swap, command)?;
    } else if let Some(fixed) = &fixed {
        config_swap::binding_version(&loaded.state_root, Some(fixed), command)?;
    }
    let staged = match commit.adding {
        Some(adding) => Some(config_swap::Staged {
            part: adding.part.clone(),
            input: Some(adding.input),
            added: recorded(&adding.record),
            bindings,
            apply: false,
        }),
        // Workflow #513 B1-4: the part staged for the dry run is the swap's own, so no copy of it
        // stays.
        None => staged_part.map(|part| config_swap::Staged {
            part,
            input: None,
            added: Value::Null,
            bindings,
            apply: false,
        }),
    };
    let mut operation = config_swap::open(
        context.host,
        paths,
        loaded,
        &candidate,
        begun.as_ref(),
        Some(context.initiator),
        staged.as_ref(),
    )?;
    // Hot slice 5 fix round 1: the aliases whose rows go, which the undo judges its two files by.
    if !left.is_empty() {
        operation
            .set_input(config_swap::UNBOUND_INPUT, json!(left))
            .map_err(|cause| operation.interrupted(cause))?;
    }
    let operation_id = operation.id().to_owned();
    // Workflow #479 INST-H: the hold's reason, whose pause of a changed instance is handed over to
    // the instance's own.
    let held_by = begun.as_ref().map(|begun| &begun.hold.reason);
    let mut swapped = match update::run(operation, loaded, update::Entered::Continued) {
        Ok(swapped) => swapped,
        // Workflow #515 START-ROLLBACK: the new file did not start and the return to the file it
        // replaced stopped before its end (a swap not put back, a Runtime found running; fix round
        // 2: its close refused): the operation stays unfinished, nothing is started, and the answer
        // says where the return stopped, the hold kept and `next` naming `op resume` of it alone.
        Err(failure) => {
            let Some(members) = deploy::config_rollback_stopped(
                context.host,
                paths,
                &loaded.state_root,
                &operation_id,
            ) else {
                return Err(failure);
            };
            return Ok(composite_exit(context, steps, failure, members));
        }
    };
    if stops(&swapped) {
        // INST-5: a stop after the swap may leave a Runtime running the added instance (Workflow
        // #453 S3: only on the path with a Runtime; the swap alone starts none).
        if let Some(adding) = commit.adding {
            let swapped_in = files::sha256_file(&paths.config())
                .is_ok_and(|(sha256, _)| sha256 == candidate.sha256);
            if live && swapped_in {
                let paused = pause_own(context, loaded, adding, held_by);
                steps.push(step(adding.pause_step(), &paused.outcome, paused.result));
                if let Some(refusal) = paused.refusal {
                    // #480 PG-2c fix round 2 (item 10): for a pause that stands, no pause by hand
                    // is named.
                    if !paused.stands {
                        add_next(
                            &mut swapped.members,
                            adding.pause_step(),
                            pause_form(adding),
                        );
                    }
                    swapped.outcome = plan::with_notes(swapped.outcome, &[refusal]);
                }
            }
            swapped
                .members
                .insert(adding.member.to_owned(), adding.record.clone());
            swapped.outcome = plan::with_notes(swapped.outcome, &adding.notes);
        }
        return Ok(stopped(context, steps, swapped));
    }
    steps.push(answer_step(context, "swap", &swapped));
    // Since 0.12.200: said at the top in every end from here on; the end above has it already.
    let noted = left_without_device(&swapped);
    // Workflow #453 S3: with no Runtime, no step `pause_added`: the next start holds the instance.
    if let Some(adding) = commit.adding.filter(|_| live) {
        let paused = pause_own(context, loaded, adding, held_by);
        steps.push(step(adding.pause_step(), &paused.outcome, paused.result));
        if let Some(refusal) = paused.refusal {
            // The added instance is not paused: the hold stays, its global pause too (INST-5b), and
            // `next` says how to pause it and, by `ways_out`, how to lift the global pause. #480
            // PG-2c fix round 2 (item 10): a pause the Runtime answered before the instance was
            // quiet stands: the hold stays all the same, and `next` names no pause by hand.
            let mut members = noted;
            for member in ["hold", "next"] {
                if let Some(value) = swapped.members.get(member) {
                    members.insert(member.to_owned(), value.clone());
                }
            }
            if !paused.stands {
                add_next(&mut members, adding.pause_step(), pause_form(adding));
            }
            members.insert(adding.member.to_owned(), adding.record.clone());
            let refusal = plan::with_notes(refusal, &adding.notes);
            return Ok(composite_exit(context, steps, refusal, members));
        }
    }
    if live {
        steps = match alive_and_release(context, loaded, command, &swapped, noted.clone(), steps) {
            Ok(steps) => steps,
            Err(exit) => return Ok(exit),
        };
    }
    let mut done = install::done(command)
        .install_operation_id(operation_id)
        .installation_changed(true);
    if let Some(adding) = commit.adding {
        done = done.alias(adding.alias.clone()).game(adding.game.clone());
    }
    let done = done.link(CauseRelation::Related, swapped.outcome.clone());
    let mut done = noting_unbound(done, command, &noted);
    if let Some(adding) = commit.adding {
        done = plan::with_notes(done, &adding.notes);
    }
    let mut members = noted;
    members.insert(
        "backup".to_owned(),
        swapped
            .members
            .get("backup")
            .cloned()
            .unwrap_or(Value::Null),
    );
    members.insert("runtime_running".to_owned(), Value::Bool(live));
    if let Some(adding) = commit.adding {
        members.insert(adding.member.to_owned(), adding.record.clone());
        if let Some(moved) = &adding.moved {
            members.insert(RUNTIME_RESTARTED.to_owned(), Value::Bool(true));
            if let Some(kept) = &moved.kept {
                members.insert(instance_device::KEPT_MEMBERS.to_owned(), kept.clone());
            }
        }
    }
    if !left.is_empty() {
        members.insert(
            config_swap::UNBOUND_INPUT.to_owned(),
            json!({"aliases": left, "note": UNBOUND_NOTE}),
        );
    }
    Ok(composite_exit(context, steps, done, members))
}

/// Hot slice 5 fix round 1: what the answer of [`commit`] says of the rows of the private binding file
/// it took out with the file, by alias.
const UNBOUND_NOTE: &str = "the rows of these aliases were taken out of the private binding file: the file \
                            put in place has no such handset, and their phone is bound to another alias \
                            too, which no start takes. undo puts both files back; config restore of the \
                            backup alone would leave these applications without their phone, to be bound \
                            again by devices bind";

/// Workflow #513 B1-2 (the coordinator's rulings 27 to 30): the hot path of `instance add`, once the
/// dry run took `candidate` as the one instance `adding` added. Under the writer lock one
/// `config_replace` operation with no hold, S0 or guards: the candidate (the part) swapped in with
/// the live file kept as `.prev-<ms>`, then the Runtime asked to apply the new file's hash and read
/// once for the three checks (`install::instance_change`); no pause, shutdown or start is asked of
/// it. The steps so far gain `apply`, the operation's answer with what its step recorded. `None`
/// when the Runtime refused the apply with a problem the restart path answers and the file was put
/// back: the caller's restart path follows; every other end is the command's answer. Fix round 1
/// (rulings 34 and 37): a live file that is no longer the one the candidate was composed from is
/// `config_base_changed` before the operation opens; only `unsupported_change` with the file put
/// back is such a problem. Workflow #513 B1-H2 (the coordinator's rulings of 12-05, 42, 51 to 53
/// and 61): an Android handset's operation carries its binding file ([`HotInputs`]): under the
/// writer lock its commit took first (none taken here then), the live binding file must still be
/// the version its part was staged against (`bindings_changed` before the operation opens, its
/// steps so far kept), and the binding file is swapped in before the configuration, then the apply
/// (a stop between the two swaps leaves a row of an alias no handset has yet, which a start only
/// notes); a refused apply puts both back, the configuration first. A handset the Runtime does not
/// watch once it applied it has `next` name its self-check.
fn hot(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    adding: &Adding,
    inputs: &HotInputs<'_>,
    steps: &mut Vec<Value>,
) -> Result<Option<Exit>, Outcome> {
    let command = adding.command;
    let candidate = inputs.candidate;
    // Ruling 53: the writer lock the commit took for the binding file is held through here; a
    // second take in this process would wait for the first.
    let _own_lock = match inputs.held {
        Some(_) => None,
        None => Some(WriterLock::take(
            paths,
            loaded.settings.lock_wait_ms,
            command,
        )?),
    };
    journal::refuse_unfinished(command, paths)?;
    // Fix round 1 (ruling 34): only onto the live file the candidate was composed from. Workflow
    // #513 B1-H2: and only over the binding file its part was staged against.
    let refused = config_swap::base_unchanged(paths, candidate, command).and_then(|()| {
        inputs.bindings.map_or(Ok(()), |swap| {
            config_swap::bindings_as_staged(swap, command)
        })
    });
    if let Err(refusal) = refused {
        return Ok(Some(composite_exit(
            context,
            std::mem::take(steps),
            refusal,
            Map::new(),
        )));
    }
    let staged = config_swap::Staged {
        part: adding.part.clone(),
        input: Some(adding.input),
        added: adding.record.clone(),
        // Ruling 42: on this path the binding file goes first.
        bindings: inputs.bindings.map(|swap| config_swap::BindingsSwap {
            first: true,
            ..swap.clone()
        }),
        apply: true,
    };
    let operation = config_swap::open(
        context.host,
        paths,
        loaded,
        candidate,
        None,
        Some(context.initiator),
        Some(&staged),
    )?;
    let operation_id = operation.id().to_owned();
    let applied = match update::run(operation, loaded, update::Entered::Continued) {
        Ok(applied) => applied,
        // The journal stays for `op resume` and `undo`: an apply with no answer leaves the file in
        // place and the step started (ruling 28).
        Err(failure) => {
            return Ok(Some(composite_exit(
                context,
                std::mem::take(steps),
                failure,
                Map::new(),
            )));
        }
    };
    let evidence = instance_change::applied(context.host, paths, &operation_id);
    let apply_step = |applied: &Answer| {
        let translated = module_answer(context, applied.clone());
        let mut result = translated.members;
        result.insert("evidence".to_owned(), evidence.clone());
        step("apply", &translated.outcome, Value::Object(result))
    };
    if stops(&applied) {
        // Fix round 1 (rulings 34 and 37): only `unsupported_change` with the file put back.
        if instance_change::restarts(&applied.outcome, &evidence) {
            steps.push(apply_step(&applied));
            return Ok(None);
        }
        return Ok(Some(stopped(context, std::mem::take(steps), applied)));
    }
    steps.push(apply_step(&applied));
    let done = install::done(command)
        .install_operation_id(operation_id.clone())
        .installation_changed(true)
        .alias(adding.alias.clone())
        .game(adding.game.clone())
        .link(CauseRelation::Related, applied.outcome.clone());
    let done = plan::with_notes(done, &adding.notes);
    let mut members = Map::new();
    members.insert(
        "backup".to_owned(),
        applied
            .members
            .get("backup")
            .cloned()
            .unwrap_or(Value::Null),
    );
    members.insert("runtime_running".to_owned(), Value::Bool(true));
    members.insert(adding.member.to_owned(), adding.record.clone());
    // Workflow #513 B1-H2 (ruling 61): the self-check the step's checks found the handset needs.
    if let Some(next) = applied.members.get("next") {
        members.insert("next".to_owned(), next.clone());
    }
    Ok(Some(composite_exit(
        context,
        std::mem::take(steps),
        done,
        members,
    )))
}

/// Workflow #513 B1-H2: what the hot path ([`hot`]) commits beside the adding: the candidate, the
/// private binding file's part an Android handset's commit staged (`None` for an emulator), and the
/// writer lock that commit took first for it, which the hot path holds as its own (ruling 53). Since
/// 0.12.201: of [`hot_device`] alike.
struct HotInputs<'a> {
    candidate: &'a config_swap::Candidate,
    bindings: Option<&'a config_swap::BindingsSwap>,
    held: Option<&'a WriterLock>,
}

/// Workflow #513 B1-H2 (the coordinator's rulings of 12-05, 40): whether `instance add` of
/// `device` asks a Runtime that applies an added instance for its dry run: an emulator, or an
/// Android handset with its binding row; an iOS handset is committed on the restart path as
/// before. Workflow #437 AG-2 (the coordinator's rulings of 12-05): an Android handset with
/// `--device-group` too, whatever the group holds: the dry run says which path it takes. Since Runtime
/// 0.12.197 a member added to a group that has one passes as the first does; hot slice 5: one whose
/// candidate also gives an application of the phone its group (`install::instance_add`, `grouped`) is
/// no single instance's change, and takes the restart path with the same pair of parts ([`commit`]).
fn applies_without_restart(device: &instance_add::DeviceAsked) -> bool {
    match device {
        instance_add::DeviceAsked::Emulator(_) => true,
        instance_add::DeviceAsked::Handset(handset) => {
            matches!(handset.system, instance_add::HandsetSystem::Android(_))
        }
    }
}

/// `instance add <alias> --game <g> --server <s> --mumu-index <n> --touch-backend <b>
/// --capture-backend <b> [--application-id <id>]` (Workflow #421 INST-5, first slice; the
/// application id since Workflow #452, without the option the one the game's root declares for the
/// server): an emulator instance added to the root's configuration, both places of it
/// (`crate::install::instance_add`), committed by
/// [`commit`] with the Runtime restarted under a hold; the new instance is paused with its own
/// reason after the start. Every refusal before the candidate is written leaves the root as it
/// was. Workflow #453 S3: with no Runtime answering, the update path's stopped rule first
/// (`runtime_running`, `owner_lock_held`, `processes_unreadable`, before the candidate is
/// written); then the candidate whose new entry starts paused, committed by the swap alone.
/// Workflow #513 B1-2: with a running Runtime whose root's Runtime manifest declares `runtime-client`
/// 21 or later (`install::instance_change::applies`), an emulator's candidate starts paused too and
/// its dry run picks the path: without a restart, or the restart as before ([`commit`]). Workflow
/// #513 B1-H2: an Android handset's candidate too ([`applies_without_restart`]; Workflow #437 AG-2:
/// one in a device group too, the dry run saying which path). An iOS handset's
/// candidate, and every candidate for a Runtime that declares less, is that of before.
fn instance_add(context: &Context<'_>, params: Params<'_>) -> Exit {
    const ADD: InstallLocation = instance_add::ADD;
    let run = || -> Result<Exit, Outcome> {
        let hot_only = install::instance_hot::requested(params)?;
        if hot_only && params.get("handset").is_some() {
            return Err(cli_line::usage_invalid(
                Some("--handset"),
                ArgumentProblem::Conflicting,
            ));
        }
        let asked = instance_add::Asked::of(params)?;
        let paths = context.paths(ADD)?;
        journal::refuse_unfinished(ADD, &paths)?;
        let loaded = plan::load(&paths, ADD)?;
        if hot_only {
            let answer = install::instance_hot::change(
                context.host,
                &paths,
                &loaded,
                &context.location.state_root,
                context.initiator,
                install::instance_hot::Edit::Add(&asked),
            )?;
            return Ok(line(context, answer));
        }
        let (composed, hot) = if running(context, &loaded, ADD)? {
            let hot = applies_without_restart(&asked.device) && instance_change::applies(&paths);
            let composed = if hot {
                instance_add::compose_starting_paused(context.host, &paths, &loaded, &asked)?
            } else {
                instance_add::compose(context.host, &paths, &loaded, &asked)?
            };
            (composed, hot)
        } else {
            crate::install::launch::refuse_running(context.host, &paths, &loaded.state_root, ADD)?;
            (
                instance_add::compose_starting_paused(context.host, &paths, &loaded, &asked)?,
                false,
            )
        };
        let part = instance_add::stage(context.host, &paths, &composed.bytes)?;
        let file = paths.root.join(&part);
        let adding = Adding::added(part, &composed.added, hot);
        commit(
            context,
            &paths,
            &loaded,
            &Commit {
                command: ADD,
                file: &file,
                sha: None,
                word: "instance",
                adding: Some(&adding),
            },
        )
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// `instance device <alias> (--handset ios --device-key <key> [--device-group <name>]
/// [--key-salt-env <NAME>] | --mumu-index <n> --touch-backend <b> --capture-backend <b>)
/// [--application-id <id>]`, or (fix round 1) `instance device <alias> --restore` (Workflow #479
/// INST-H; `crate::install::instance_device`; Workflow #479 INST-HA: or `--handset android
/// --device-key <key> --touch-backend <b> --capture-backend <b>`; Workflow #437 AG-2: with
/// `[--device-group <name>]`): what device
/// drives an instance of the root's configuration, changed while the Runtime runs. No Runtime
/// answering is `runtime_not_running` before anything is written: the run-time instructions it
/// holds cannot be read, and one the new entry cannot carry would refuse its next start. Then the
/// candidate (an instruction in the way `instance_instruction_conflict`), staged beside the live
/// file and committed by [`commit`] with the private binding file: the handset's row written, or
/// the emulator's taken out; after the start the instance is paused with its own reason. Since 0.12.201
/// a running Runtime that takes the change applies it without a restart ([`hot_device`]), the instance
/// paused with that reason before a file is moved. `--hot-only` forbids a restart on every form.
fn instance_device(context: &Context<'_>, params: Params<'_>) -> Exit {
    const DEVICE: InstallLocation = instance_device::DEVICE;
    let run = || -> Result<Exit, Outcome> {
        let asked = instance_device::Asked::of(params)?;
        let paths = context.paths(DEVICE)?;
        journal::refuse_unfinished(DEVICE, &paths)?;
        let loaded = plan::load(&paths, DEVICE)?;
        if !running(context, &loaded, DEVICE)? {
            return Err(install::refusal(DEVICE, InstallRefusal::RuntimeNotRunning)
                .path(&loaded.state_root));
        }
        let instructions = context
            .host
            .runtime()
            .config(&loaded.state_root, &paths.root)
            .map_err(|cause| {
                install::refusal(DEVICE, InstallRefusal::RuntimeNotRunning)
                    .path(&loaded.state_root)
                    .joined(CauseRelation::CausedBy, cause)
            })?
            .instructions;
        let composed =
            instance_device::compose(context.host, &paths, &loaded, &asked, &instructions)?;
        let part = instance_add::stage(context.host, &paths, &composed.bytes)?;
        let file = paths.root.join(&part);
        let adding = Adding::changed(
            part,
            &composed.changed,
            switch(params, instance_change::HOT_ONLY),
        );
        commit(
            context,
            &paths,
            &loaded,
            &Commit {
                command: DEVICE,
                file: &file,
                sha: None,
                word: "instance",
                adding: Some(&adding),
            },
        )
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// `instance remove <alias>` (Workflow #513 B1-3b; the coordinator's rulings 88 to 96 on board
/// #513; `contracts/install-cli.md`, "Removing an instance"): the instance taken out of the root's
/// configuration while the Runtime runs, without a restart. The candidate first
/// (`instance_remove::compose`: an alias the file has not is `instance_invalid`, nothing written;
/// External runners L1: so is one an external runner is attached to, `next` naming the removal of
/// each such runner, `external_runner_remove`), then one read of the Runtime's status (ruling 90; one
/// that cannot be read is `processes_unreadable`); the candidate is staged beside the live file and
/// every refusal after it names `config replace` of it (`next.config_replace`, the restart path;
/// ruling 88): no Runtime
/// answering is `runtime_not_running`, and one whose root's Runtime manifest declares less than
/// `runtime-client` 21 is not asked, `interface_edge` with that edge (`edges`). Fix round 1 (ruling
/// 101): the way out is named only while the live file is still the one the candidate was composed
/// from, else `config_base_changed` ([`refused_with_way_out`]). Then [`remove_commit`].
fn instance_remove(context: &Context<'_>, params: Params<'_>) -> Exit {
    const REMOVE: InstallLocation = instance_remove::REMOVE;
    let run = || -> Result<Exit, Outcome> {
        let asked = instance_remove::Asked::of(params)?;
        let paths = context.paths(REMOVE)?;
        journal::refuse_unfinished(REMOVE, &paths)?;
        let loaded = plan::load(&paths, REMOVE)?;
        if install::instance_hot::requested(params)? {
            let answer = install::instance_hot::change(
                context.host,
                &paths,
                &loaded,
                &context.location.state_root,
                context.initiator,
                install::instance_hot::Edit::Remove(&asked),
            )?;
            return Ok(line(context, answer));
        }
        let composed = instance_remove::compose(&paths, &loaded, &asked)?;
        // External runners L1: a runner attached to the instance would name one the file no longer
        // has, which every start refuses: refused before anything is written, `next` naming the
        // removal of each.
        let attached = external_runner::attached_to(&loaded.config, &asked.alias);
        if let Some(first) = attached.first() {
            let refusal = install::refusal(REMOVE, InstallRefusal::InstanceInvalid)
                .alias(asked.alias.clone())
                .config_key(EXTERNAL_RUNNERS)
                .external_runner(first.clone());
            let removals = attached
                .iter()
                .map(|runner| json!(["external-runner", "remove", runner]))
                .collect::<Vec<_>>();
            let mut members = Map::new();
            add_next(
                &mut members,
                "external_runner_remove",
                Value::Array(removals),
            );
            return Ok(composite_exit(context, Vec::new(), refusal, members));
        }
        let live = running(context, &loaded, REMOVE)?;
        let part = instance_add::stage(context.host, &paths, &composed.bytes)?;
        let file = paths.root.join(&part);
        if !live {
            let refusal = install::refusal(REMOVE, InstallRefusal::RuntimeNotRunning)
                .path(&loaded.state_root);
            return Ok(refused_with_way_out(
                context,
                &paths,
                &loaded,
                &file,
                REMOVE,
                Vec::new(),
                refusal,
                Map::new(),
            ));
        }
        if !instance_change::applies(&paths) {
            let mut members = Map::new();
            members.insert(
                "edges".to_owned(),
                json!([instance_change::apply_edge(&paths)]),
            );
            let refusal = install::refusal(REMOVE, InstallRefusal::InterfaceEdge).count(1_u32);
            return Ok(refused_with_way_out(
                context,
                &paths,
                &loaded,
                &file,
                REMOVE,
                Vec::new(),
                refusal,
                members,
            ));
        }
        remove_commit(context, &paths, &loaded, &composed, &part, &file)
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Workflow #513 B1-3b (rulings 88 and 101): the end of an `instance remove` refused before
/// anything is held or swapped: `refusal` with `members` and the steps so far, `next` naming
/// `config replace` of the candidate `file` while the live file is still the one it was composed
/// from (`instance_remove::way_out`); else `config_base_changed` naming the live file, `refusal`
/// its related link, and no way out. External runners E3: of the command `command`, whose change of
/// an external runner stops the same way.
#[allow(clippy::too_many_arguments)]
fn refused_with_way_out(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    file: &Path,
    command: InstallLocation,
    steps: Vec<Value>,
    refusal: Outcome,
    mut members: Map<String, Value>,
) -> Exit {
    match instance_remove::way_out(paths, loaded, file, command) {
        Ok(way_out) => {
            members.extend(way_out);
            composite_exit(context, steps, refusal, members)
        }
        Err(moved) => composite_exit(
            context,
            steps,
            moved.joined(CauseRelation::Related, refusal),
            members,
        ),
    }
}

/// Workflow #513 B1-3b (rulings 88 to 96): the commit of `instance remove`'s candidate `file` (the
/// part `part` beside the live file) to a running Runtime that serves `ApplyInstanceChange`. The
/// live build's check-config judges it (`config_swap::candidate`), then the dry run of the removal
/// (`instance_change::dry_run`): a refusal whose problem the restart path answers, or a Runtime
/// that does not know the request, is `config_refused_by_target` (its answer the cause) naming
/// `config replace` of the candidate; another is that refusal; neither holds or swaps anything.
/// Under the writer lock, the hold of the target alone (ruling 90: `place`'s hold of some
/// instances, `instance.removing`, no global pause; another party's pause of it is kept and none is
/// set), then one `config_replace` operation: its pause step (which refuses a live file changed
/// since the candidate was composed, `config_base_changed`, and hands its pause back), the swap,
/// and the step `apply_change` (`instance_change`: the apply, its refusal and its checks). Its
/// answer has the steps `check_config`, `dry_run`, `pause` and `apply` ([`applied_steps`]); an
/// apply with no answer leaves the file and the pause, `next` naming `op resume` (ruling 92). Hot
/// slice 5 (`contracts/install-cli.md`, "The applications of one phone"): a handset's row of the private
/// binding file is taken out in the same operation (`devices::stage_unbinding`, nothing when the file has
/// none), under the writer lock taken first; check-config judges the candidate with that part, and both
/// files are in place, the configuration's swap first, before the apply. A failure of either swap puts
/// both back (`config_swap::swap_failed`), and so does a refused apply. An instance or a phone that is
/// not free now restarts nothing: the answer says who has it and until when
/// (`instance_change::waits_for`).
fn remove_commit(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    composed: &instance_remove::Composed,
    part: &str,
    file: &Path,
) -> Result<Exit, Outcome> {
    const REMOVE: InstallLocation = instance_remove::REMOVE;
    let removed = &composed.removed;
    let record = removed.value();
    // Hot slice 5: a handset's row goes with its entry: the binding file's part is written under the
    // writer lock, as a binding added is, and check-config judges both.
    let early_lock = if removed.handset {
        let lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, REMOVE)?;
        journal::refuse_unfinished(REMOVE, paths)?;
        Some(lock)
    } else {
        None
    };
    let binding_writer = if removed.handset {
        Some(devices::binding_writer(&locate::configured_state_root(
            file,
        )?)?)
    } else {
        None
    };
    let bindings = if let Some(writer) = &binding_writer {
        let staged = devices::stage_unbinding(file, &removed.alias, context.host.now_unix_ms())?;
        config_swap::guarded_destination(writer, &staged.live, REMOVE)?;
        bindings_swap(staged, false)
    } else {
        None
    };
    let candidate = config_swap::candidate(
        context.host,
        paths,
        loaded,
        REMOVE,
        file,
        None,
        bindings.as_ref().map(|swap| swap.part.as_path()),
    )?;
    let mut checked = json!({"file": files::plain(&candidate.path), "sha256": candidate.sha256});
    if let Some(swap) = &bindings {
        checked["device_bindings"] = json!(files::plain(&swap.part));
    }
    let mut steps = vec![step(
        "check_config",
        &install::done(InstallLocation::CheckConfig),
        checked,
    )];
    match instance_change::dry_run(
        context.host,
        loaded,
        &candidate,
        part,
        &record,
        InstanceChangeKind::Remove,
        REMOVE,
    ) {
        Ok(instance_change::DryRun::Applies(change)) => {
            steps.push(step("dry_run", &install::done(REMOVE), json!(change)));
        }
        Ok(instance_change::DryRun::Restart(refused)) => {
            let keys = instance_change::restart_result(&refused);
            steps.push(step("dry_run", &refused, keys));
            let refusal = install::refusal(REMOVE, InstallRefusal::ConfigRefusedByTarget)
                .path(&candidate.path)
                .joined(CauseRelation::CausedBy, refused);
            return Ok(refused_with_way_out(
                context,
                paths,
                loaded,
                file,
                REMOVE,
                steps,
                refusal,
                Map::new(),
            ));
        }
        Err(refusal) => return Ok(composite_exit(context, steps, refusal, Map::new())),
    }
    let _lock = match early_lock {
        Some(lock) => lock,
        None => {
            let lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, REMOVE)?;
            journal::refuse_unfinished(REMOVE, paths)?;
            lock
        }
    };
    let hold = HoldInputs {
        reason: instance_remove::pause_reason()?,
        known: BTreeMap::new(),
        only: Some(vec![removed.alias.clone()]),
        global: false,
    };
    let again = || instance_change::remove_again(&removed.alias);
    // PAUSE-EXPIRY fix round 2: a removal that would take an instance another party holds with a
    // deadline is refused before anything is recorded or paused (`Refuse`). Hot slice 5: the answer
    // says whose hold it is and until when.
    let begun = match deploy::hold_start(
        context.host,
        paths,
        loaded,
        REMOVE,
        &hold,
        false,
        &[],
        context.face(),
        DeadlinePauses::Refuse,
    ) {
        Ok(Ok(begun)) => begun,
        Ok(Err(answer)) => return Ok(stopped(context, steps, answer)),
        Err(refusal) => {
            let mut members = Map::new();
            if !instance_change::waits_for(&mut members, &refusal, Some(again())) {
                return Err(refusal);
            }
            return Ok(composite_exit(context, steps, refusal, members));
        }
    };
    // Hot slice 5: another hand's change of the binding file since its part was staged.
    if let Some(swap) = &bindings
        && let Err(refusal) = config_swap::bindings_as_staged(swap, REMOVE)
    {
        return Ok(composite_exit(context, steps, refusal, Map::new()));
    }
    let staged = config_swap::Staged {
        part: part.to_owned(),
        input: Some(config_swap::REMOVED_INPUT),
        added: record,
        bindings,
        apply: true,
    };
    let operation = config_swap::open(
        context.host,
        paths,
        loaded,
        &candidate,
        Some(&begun),
        Some(context.initiator),
        Some(&staged),
    )?;
    let operation_id = operation.id().to_owned();
    let mut applied = match update::run(operation, loaded, update::Entered::Continued) {
        Ok(applied) => applied,
        // Ruling 92: no answer settles the apply: the file and the pause stay, the journal is
        // unfinished, for `op resume`.
        Err(failure) => {
            applied_steps(
                context,
                paths,
                REMOVE,
                &operation_id,
                (&failure, None),
                &mut steps,
            );
            let mut members = Map::new();
            add_next(
                &mut members,
                "resume",
                json!(["op", "resume", operation_id]),
            );
            return Ok(composite_exit(context, steps, failure, members));
        }
    };
    applied_steps(
        context,
        paths,
        REMOVE,
        &operation_id,
        (&applied.outcome, Some(&applied)),
        &mut steps,
    );
    if stops(&applied) {
        // Hot slice 5: another party's hold set between the hold's reads and its pause step refuses the
        // operation there, with no way on of its own: the same way on as above. Fix round 1: an answer
        // that says how the two files stand said its own, or that there is none.
        let said = ["next", config_swap::PAIR]
            .iter()
            .any(|member| applied.members.contains_key(*member));
        if !said {
            instance_change::waits_for(&mut applied.members, &applied.outcome, Some(again()));
        }
        return Ok(stopped(context, steps, applied));
    }
    let done = install::done(REMOVE)
        .install_operation_id(operation_id)
        .installation_changed(true)
        .alias(removed.alias.clone())
        .game(removed.game.clone())
        .link(CauseRelation::Related, applied.outcome.clone());
    let mut members = Map::new();
    members.insert(
        "backup".to_owned(),
        applied
            .members
            .get("backup")
            .cloned()
            .unwrap_or(Value::Null),
    );
    members.insert("runtime_running".to_owned(), Value::Bool(true));
    Ok(composite_exit(context, steps, done, members))
}

/// Workflow #513 B1-4: what [`hot_change`] commits: the candidate, its part beside the live file
/// (staged for the dry run) and the change the running Runtime's dry run answered.
struct HotChange<'a> {
    candidate: &'a config_swap::Candidate,
    part: &'a str,
    change: &'a InstanceChange,
}

/// Workflow #513 B1-4 (`contracts/install-cli.md`, "Replacing the configuration without a restart"):
/// the hot path of `config replace` and `config restore`, once the running Runtime's dry run took the
/// file as one instance's entry changed. Under the writer lock, while the live file is still the one
/// the command read (`config_base_changed` otherwise, before anything is held or swapped; fix round
/// 1), one `config_replace` operation with no close and no start: when a changed member needs the
/// instance quiet, the hold of that one instance (`place`'s hold of some instances: another party's
/// pause of it is kept and none is set, no other instance is held, no global pause), then the file
/// swapped in (the live one kept as `.prev-<ms>`), the apply of its hash with its checks
/// (`install::instance_change`) and the hold's release. Another party's pause of it with a deadline (a
/// takeover) refuses the command before anything is held or swapped, `next` the way on from it. The
/// steps so far gain `pause` and `apply` ([`applied_steps`]). `None` when the Runtime refused the
/// apply `unsupported_change`, the file is put back and nothing of the hold stays: the caller's
/// restart path follows; every other end is the command's answer, an apply with no answer naming `op
/// resume`.
fn hot_change(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    commit: &Commit<'_>,
    hot: &HotChange<'_>,
    steps: &mut Vec<Value>,
) -> Result<Option<Exit>, Outcome> {
    let command = commit.command;
    let alias = hot.change.instance_alias.clone().unwrap_or_default();
    let quiet = hot.change.needs_quiet();
    let _lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, command)?;
    journal::refuse_unfinished(command, paths)?;
    // Fix round 1: only onto the live file the file was judged against, as `instance add` commits:
    // another hand's change since would only be found by the Runtime once swapped over.
    if let Err(refusal) = config_swap::base_unchanged(paths, hot.candidate, command) {
        return Ok(Some(composite_exit(
            context,
            std::mem::take(steps),
            refusal,
            Map::new(),
        )));
    }
    let again = || instance_change::replace_with(&hot.candidate.path);
    let begun = if quiet {
        let hold = HoldInputs {
            reason: hold_reason(context, commit.word)?,
            known: BTreeMap::new(),
            only: Some(vec![alias.clone()]),
            global: false,
        };
        // The Runtime runs on, so another party's pause of the instance that ends by a deadline of
        // its own is refused as a removal refuses it (`Refuse`): the instance is not given another
        // application or package under the hands of who holds it. Fix round 1 (the coordinator's
        // ruling): nor is the Runtime restarted for it, though a restart would borrow that pause;
        // the refusal names the hold and `next` the way on from it (`instance_change::way_on`).
        match deploy::hold_start(
            context.host,
            paths,
            loaded,
            command,
            &hold,
            false,
            &[],
            context.face(),
            DeadlinePauses::Refuse,
        ) {
            Ok(Ok(begun)) => Some(begun),
            Ok(Err(answer)) => {
                return Ok(Some(stopped(context, std::mem::take(steps), answer)));
            }
            Err(refusal) => {
                let mut members = Map::new();
                if !instance_change::way_on(&mut members, &refusal, again()) {
                    return Err(refusal);
                }
                return Ok(Some(composite_exit(
                    context,
                    std::mem::take(steps),
                    refusal,
                    members,
                )));
            }
        }
    } else {
        None
    };
    let mut record = json!({
        "alias": alias,
        "instance_id": hot.change.instance_id,
        "changed_members": hot.change.changed_members,
        "quiet": quiet,
    });
    if let Some(begun) = &begun {
        record["pause_reason"] = json!(begun.hold.reason);
    }
    let staged = config_swap::Staged {
        part: hot.part.to_owned(),
        input: Some(config_swap::CHANGED_INPUT),
        added: record.clone(),
        bindings: None,
        apply: true,
    };
    let operation = config_swap::open(
        context.host,
        paths,
        loaded,
        hot.candidate,
        begun.as_ref(),
        Some(context.initiator),
        Some(&staged),
    )?;
    let operation_id = operation.id().to_owned();
    let mut applied = match update::run(operation, loaded, update::Entered::Continued) {
        Ok(applied) => applied,
        // No answer settles the apply (or the operation stopped elsewhere): the file and the pause
        // stay as they are, the journal unfinished, for `op resume`.
        Err(failure) => {
            applied_steps(
                context,
                paths,
                command,
                &operation_id,
                (&failure, None),
                steps,
            );
            let mut members = Map::new();
            add_next(
                &mut members,
                "resume",
                json!(["op", "resume", operation_id]),
            );
            return Ok(Some(composite_exit(
                context,
                std::mem::take(steps),
                failure,
                members,
            )));
        }
    };
    applied_steps(
        context,
        paths,
        command,
        &operation_id,
        (&applied.outcome, Some(&applied)),
        steps,
    );
    if stops(&applied) {
        let evidence = instance_change::applied(context.host, paths, &operation_id);
        // The restart path holds every instance itself: nothing of this hold may stay under it.
        let nothing_held = begun.is_none() || deploy::handed_back(&applied.members);
        if nothing_held && instance_change::restarts(&applied.outcome, &evidence) {
            return Ok(None);
        }
        // Fix round 1: another party's hold set between the hold's reads and its pause step refuses
        // the operation there: the same way on.
        instance_change::way_on(&mut applied.members, &applied.outcome, again());
        return Ok(Some(stopped(context, std::mem::take(steps), applied)));
    }
    let done = install::done(command)
        .install_operation_id(operation_id)
        .installation_changed(true)
        .alias(alias)
        .link(CauseRelation::Related, applied.outcome.clone());
    let mut members = Map::new();
    members.insert(
        "backup".to_owned(),
        applied
            .members
            .get("backup")
            .cloned()
            .unwrap_or(Value::Null),
    );
    members.insert("runtime_running".to_owned(), Value::Bool(true));
    members.insert("changed".to_owned(), record);
    // Workflow #513 hot slice 4: `backends`, whether the backends a changed entry names opened. Since
    // 0.12.200: `device`, the emulator a changed entry was on and the one it is on now. Since 0.12.205:
    // the handsets of the file without a phone.
    for member in [
        "hold",
        "next",
        instance_change::BACKENDS,
        instance_change::DEVICE,
        deploy::UNBOUND_HANDSETS,
    ] {
        if let Some(value) = applied.members.get(member) {
            members.insert(member.to_owned(), value.clone());
        }
    }
    let done = noting_unbound(done, command, &members);
    Ok(Some(composite_exit(
        context,
        std::mem::take(steps),
        done,
        members,
    )))
}

/// Since 0.12.205 (`contracts/install-cli.md`, "A handset without a phone"): the outcome `done` of the
/// composite `command` with the caveat `handsets_unbound` on itself, not only on the operation's outcome
/// linked below it, for the handsets `members` name ([`deploy::UNBOUND_HANDSETS`]); `done` as it is when
/// they name none, as in the answer of a command that changes a single instance.
fn noting_unbound(
    done: Outcome,
    command: InstallLocation,
    members: &Map<String, Value>,
) -> Outcome {
    let aliases = members
        .get(deploy::UNBOUND_HANDSETS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|alias| alias.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    if aliases.is_empty() {
        return done;
    }
    plan::with_notes(done, &[deploy::unbound_caveat(command, &aliases)])
}

/// Since 0.12.201 (Workflow #513; the coordinator's rulings of 12-28; `contracts/install-cli.md`, "Between
/// an emulator and a handset without a restart"): the path of `instance device` without a restart, once
/// the running Runtime's dry run took the candidate as the change of `adding`'s one entry. Under the writer
/// lock the commit took for the binding file, while both live files are the ones the command read
/// (`config_base_changed`, `bindings_changed` otherwise, nothing held or swapped), one `config_replace`
/// operation with no close and no start: the hold of that one instance with `instance.device_changed`,
/// drained to `released` before a file is moved (another party's pause of it, and one an earlier change
/// left, is kept and none set; one with a deadline refuses the command, `waiting_for` saying whose);
/// then both files, the binding file first where its row goes in and last where it goes out, the reverse of
/// the restart path's order; then the apply with its checks (`install::instance_change`). Nothing ends the
/// hold: the answer keeps it and `next` names the resume a person ends it with
/// (`install::instance_change::say_moved`). The steps so far gain `pause` and `apply` ([`applied_steps`]).
/// `None` only when restarts are allowed, the Runtime refused the apply `unsupported_change`, both files
/// are put back and nothing of the hold stays: the caller restarts with the same pair of parts.
/// Every other end is the command's answer, which says that the Runtime was not restarted; an apply
/// with no answer names `op resume`.
fn hot_device(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    adding: &Adding,
    mut record: Value,
    inputs: &HotInputs<'_>,
    steps: &mut Vec<Value>,
) -> Result<Option<Exit>, Outcome> {
    let command = adding.command;
    let candidate = inputs.candidate;
    let ends = |steps: &mut Vec<Value>, top: Outcome, mut members: Map<String, Value>| {
        members.insert(RUNTIME_RESTARTED.to_owned(), Value::Bool(false));
        Ok(Some(composite_exit(
            context,
            std::mem::take(steps),
            top,
            members,
        )))
    };
    let _own_lock = match inputs.held {
        Some(_) => None,
        None => Some(WriterLock::take(
            paths,
            loaded.settings.lock_wait_ms,
            command,
        )?),
    };
    journal::refuse_unfinished(command, paths)?;
    if let Err(refusal) = config_swap::base_unchanged(paths, candidate, command) {
        return ends(steps, refusal, Map::new());
    }
    let hot_only = adding.moved.as_ref().is_some_and(|moved| moved.hot_only);
    if hot_only {
        record[instance_change::HOT_ONLY] = Value::Bool(true);
    }
    let hold = HoldInputs {
        reason: adding.reason.clone(),
        known: BTreeMap::new(),
        only: Some(vec![adding.alias.clone()]),
        global: false,
    };
    let begun = match deploy::hold_start(
        context.host,
        paths,
        loaded,
        command,
        &hold,
        false,
        &[],
        context.face(),
        DeadlinePauses::Refuse,
    ) {
        Ok(Ok(begun)) => begun,
        Ok(Err(answer)) => {
            let answer = module_answer(context, answer);
            return ends(steps, answer.outcome, answer.members);
        }
        Err(refusal) => {
            let mut members = Map::new();
            if !instance_change::device_way_on(&mut members, &refusal, &record) {
                return Err(refusal);
            }
            return ends(steps, refusal, members);
        }
    };
    let checked = match inputs.bindings {
        Some(swap) => config_swap::bindings_as_staged(swap, command),
        None => config_swap::binding_version(
            &loaded.state_root,
            record.get(config_swap::FIXED_BINDINGS),
            command,
        ),
    };
    if let Err(refusal) = checked {
        return ends(steps, refusal, Map::new());
    }
    let staged = config_swap::Staged {
        part: adding.part.clone(),
        input: Some(adding.input),
        added: record,
        bindings: inputs.bindings.map(|swap| config_swap::BindingsSwap {
            first: !swap.first,
            ..swap.clone()
        }),
        apply: true,
    };
    let operation = config_swap::open(
        context.host,
        paths,
        loaded,
        candidate,
        Some(&begun),
        Some(context.initiator),
        Some(&staged),
    )?;
    let operation_id = operation.id().to_owned();
    let mut applied = match update::run(operation, loaded, update::Entered::Continued) {
        Ok(applied) => applied,
        // No answer settles the apply (or the operation stopped elsewhere): the files and the pause stay
        // as they are, the journal unfinished, for `op resume`.
        Err(failure) => {
            applied_steps(
                context,
                paths,
                command,
                &operation_id,
                (&failure, None),
                steps,
            );
            let mut members = Map::new();
            add_next(
                &mut members,
                "resume",
                json!(["op", "resume", operation_id]),
            );
            return ends(steps, failure, members);
        }
    };
    applied_steps(
        context,
        paths,
        command,
        &operation_id,
        (&applied.outcome, Some(&applied)),
        steps,
    );
    if stops(&applied) {
        let evidence = instance_change::applied(context.host, paths, &operation_id);
        // The restart path holds every instance itself: nothing of this hold may stay under it.
        let nothing_held = begun.held.is_empty() || deploy::handed_back(&applied.members);
        if !hot_only && nothing_held && instance_change::restarts(&applied.outcome, &evidence) {
            return Ok(None);
        }
        // Another party's hold set between the hold's reads and its pause step refuses the operation
        // there, with no way on of its own; an answer that names one, or says how two files stand, has it.
        let said = ["next", config_swap::PAIR]
            .iter()
            .any(|member| applied.members.contains_key(*member));
        if !said {
            instance_change::device_way_on(&mut applied.members, &applied.outcome, &staged.added);
        }
        let applied = module_answer(context, applied);
        return ends(steps, applied.outcome, applied.members);
    }
    let done = install::done(command)
        .install_operation_id(operation_id)
        .installation_changed(true)
        .alias(adding.alias.clone())
        .game(adding.game.clone())
        .link(CauseRelation::Related, applied.outcome.clone());
    let mut members = Map::new();
    members.insert("runtime_running".to_owned(), Value::Bool(true));
    members.insert(adding.member.to_owned(), adding.record.clone());
    for member in [
        "backup",
        "hold",
        "next",
        instance_change::DEVICE,
        instance_device::KEPT_MEMBERS,
    ] {
        if let Some(value) = applied.members.get(member) {
            members.insert(member.to_owned(), value.clone());
        }
    }
    ends(steps, done, members)
}

/// Workflow #513 B1-3b (ruling 96): the steps of `instance remove`'s operation `operation_id` its
/// answer lists after `check_config` and `dry_run`, in `instance add`'s shape: `pause` once the
/// hold's pause step began (done, or the operation's outcome where it ended in it; its state and
/// what it recorded: the instance held, its drain, its own pause), then `apply` once the step
/// `apply_change` began (the operation's answer, in the module's words, or its failure, with what
/// that step recorded as `evidence`). `ended` is the operation's outcome and, when it answered, its
/// answer. A journal that cannot be read adds none. Workflow #513 B1-4: and of a changed entry's
/// ([`hot_change`]), `command` the command of both.
fn applied_steps(
    context: &Context<'_>,
    paths: &Paths,
    command: InstallLocation,
    operation_id: &str,
    ended: (&Outcome, Option<&Answer>),
    steps: &mut Vec<Value>,
) {
    let (outcome, answered) = ended;
    let Ok(operation) = Operation::load(context.host, paths, operation_id, InstallLocation::Status)
    else {
        return;
    };
    let journal = operation.journal();
    let began = |kind: StepKind| {
        journal
            .steps
            .iter()
            .find(|found| found.kind == kind && found.state != StepState::Planned)
    };
    if let Some(paused) = began(StepKind::Pause) {
        let ended = if paused.state == StepState::Done {
            install::done(command)
        } else {
            outcome.clone()
        };
        steps.push(step(
            "pause",
            &ended,
            json!({"state": paused.state, "evidence": paused.evidence}),
        ));
    }
    if let Some(applied) = began(StepKind::ApplyChange) {
        let evidence = applied.evidence.clone().unwrap_or(Value::Null);
        steps.push(match answered {
            Some(answered) => {
                let translated = module_answer(context, answered.clone());
                let mut result = translated.members;
                result.insert("evidence".to_owned(), evidence);
                step("apply", &translated.outcome, Value::Object(result))
            }
            None => step("apply", outcome, json!({"evidence": evidence})),
        });
    }
}

/// External runners E3 (`contracts/install-cli.md`, "Changing one external runner"): the rows
/// `external-runner add`, `external-runner remove <runner>` and `external-runner update <runner>` on
/// the root's own configuration. The change is composed from the live file
/// (`crate::install::runner_edit`); with `--plan` that is the answer, and nothing is written or
/// started. Else what is registered must be what the caller looked at (`--expect`), and
/// [`runner_commit`] puts it in place; a change that leaves the entry as it is changes nothing.
/// External runners L1: one that attaches the runner to an application, `--plan` too, is refused
/// `interface_edge` with that edge (`edges`) for a root whose Runtime manifest declares less than the
/// `actingd-config` revision its entry needs (`install::runner_change::reads_attachment`).
fn external_runner_change(context: &Context<'_>, name: &str, params: Params<'_>) -> Exit {
    let Some(action) = runner_edit::Action::of(name) else {
        return unknown_row(name);
    };
    let command = action.location();
    let run = || -> Result<Exit, Outcome> {
        let asked = runner_edit::Asked::of(action, params)?.in_root(Some(&context.location.root));
        let paths = context.paths(command)?;
        if !asked.plan {
            journal::refuse_unfinished(command, &paths)?;
        }
        let loaded = plan::load(&paths, command)?;
        // External runners L1: an entry this root's Runtime could not read is never written, whether
        // one runs or not, nor is it shown as a plan.
        if asked.attaches() && !runner_change::reads_attachment(&paths) {
            let mut members = Map::new();
            members.insert(
                "edges".to_owned(),
                json!([runner_change::attachment_edge(&paths)]),
            );
            let refusal = install::refusal(command, InstallRefusal::InterfaceEdge).count(1_u32);
            return Ok(composite_exit(context, Vec::new(), refusal, members));
        }
        let config = paths.config();
        let live = files::read_all(&config).map_err(|cause| {
            install::refusal(command, InstallRefusal::ConfigUnreadable)
                .path(&config)
                .caused_by(cause)
        })?;
        let mut composed = runner_edit::compose(&asked, &config, &live)?;
        if !asked.plan {
            asked.expects(&composed)?;
            if let Some(bytes) = &composed.bytes {
                return runner_commit(context, &paths, &loaded, command, &composed, bytes);
            }
        }
        // The plan, or a change that leaves the entry as it is.
        let mut warnings = Vec::new();
        let sha256 = format!("sha256:{}", files::sha256_bytes(&live));
        let seen = external_runner::read_in_effect(Some(context), &sha256, &mut warnings);
        let mut members = std::mem::take(&mut composed.members);
        if asked.plan {
            members.extend(composed.planned());
            // What a running Runtime would take besides, said before anyone agrees to the change.
            members.insert(
                runner_change::ALSO.to_owned(),
                composed.also_takes_effect(seen.section.as_ref()),
            );
        } else {
            members.insert("unchanged".to_owned(), Value::Bool(true));
        }
        members.insert(
            external_runner::CONFIG.to_owned(),
            external_runner::file_member(&config, &sha256, seen.file),
        );
        external_runner::with_warnings(&mut members, &warnings);
        let done = install::done(command)
            .path(&config)
            .external_runner(composed.runner)
            .installation_changed(false);
        Ok(cli_line::success(members, &done))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// External runners E3: the commit of `composed`, whose file is `bytes`: staged beside the live one
/// and judged by the live build's check-config, then, while a Runtime runs, by its dry run
/// (`install::runner_change::dry_run`). What only a restart would take (a Runtime whose manifest
/// declares less than `runtime-client` 38, `interface_edge` with that edge; a file that differs from
/// the one in use elsewhere too, or an answer of none, `config_refused_by_target`) stops here with
/// nothing swapped, `next` naming `config replace` of the candidate: the command never restarts a
/// Runtime. Then one `config_replace` operation under the writer lock, only onto the live file the
/// change was composed from: the swap and the step `apply_change`, with no hold and no pause; with no
/// Runtime running, after the stopped rule, the swap alone, which the next start reads. Its answer
/// has the change's members, `backup`, `runtime_running`, `applied`, the other runners that took
/// effect with it (`also_takes_effect`, journalled with the change), External runners E4 the tasks a
/// pause still holds over a runner it registered when the Runtime names any (`paused_tasks`), and the
/// steps `check_config`, `dry_run`, `apply` (or `swap`); an apply with no answer leaves the file,
/// `next` naming `op resume` and `undo`.
fn runner_commit(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    command: InstallLocation,
    composed: &runner_edit::Composed,
    bytes: &[u8],
) -> Result<Exit, Outcome> {
    let part = instance_add::stage(context.host, paths, bytes)?;
    let file = paths.root.join(&part);
    let candidate =
        config_swap::candidate(context.host, paths, loaded, command, &file, None, None)?;
    let mut steps = vec![step(
        "check_config",
        &install::done(InstallLocation::CheckConfig),
        json!({"file": files::plain(&candidate.path), "sha256": candidate.sha256}),
    )];
    let stops_here = |steps: Vec<Value>, refusal: Outcome, members: Map<String, Value>| {
        Ok(refused_with_way_out(
            context, paths, loaded, &file, command, steps, refusal, members,
        ))
    };
    let live = running(context, loaded, command)?;
    let mut record = composed.record();
    let mut already = false;
    let mut warnings = Vec::new();
    // The other runners that take effect with this one, read while the Runtime uses its own file.
    let also = if live {
        let base = format!("sha256:{}", candidate.live_sha256);
        let seen = external_runner::read_in_effect(Some(context), &base, &mut warnings);
        composed.also_takes_effect(seen.section.as_ref())
    } else {
        Value::Null
    };
    if also.as_array().is_some_and(|rows| !rows.is_empty()) {
        record[runner_change::ALSO] = also.clone();
    }
    if live {
        if !runner_change::applies(paths) {
            let mut members = Map::new();
            members.insert(
                "edges".to_owned(),
                json!([instance_change::apply_edge_at(
                    paths,
                    runner_change::APPLY_REVISION
                )]),
            );
            let refusal = install::refusal(command, InstallRefusal::InterfaceEdge)
                .external_runner(composed.runner.clone())
                .count(1_u32);
            return stops_here(steps, refusal, members);
        }
        match runner_change::dry_run(context.host, loaded, &candidate, &part, command) {
            Ok(runner_change::DryRun::Applies(change)) => {
                steps.push(step("dry_run", &install::done(command), json!(change)));
                already = change.kind == InstanceChangeKind::Unchanged;
            }
            Ok(runner_change::DryRun::Stops(answer)) => {
                steps.push(step("dry_run", &answer, Value::Null));
                let refusal = runner_change::refused_by_target(command, &candidate.path, answer)
                    .external_runner(composed.runner.clone());
                return stops_here(steps, refusal, Map::new());
            }
            Err(refusal) => return Ok(composite_exit(context, steps, refusal, Map::new())),
        }
    }
    if already {
        record[runner_change::ALREADY] = Value::Bool(true);
    }
    let _lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, command)?;
    journal::refuse_unfinished(command, paths)?;
    if let Err(refusal) = config_swap::base_unchanged(paths, &candidate, command) {
        return Ok(composite_exit(context, steps, refusal, Map::new()));
    }
    if !live {
        crate::install::launch::refuse_running(context.host, paths, &loaded.state_root, command)?;
    }
    let staged = config_swap::Staged {
        part,
        input: Some(config_swap::RUNNER_INPUT),
        added: record,
        bindings: None,
        apply: live,
    };
    let operation = config_swap::open(
        context.host,
        paths,
        loaded,
        &candidate,
        None,
        Some(context.initiator),
        Some(&staged),
    )?;
    let operation_id = operation.id().to_owned();
    let ended = match update::run(operation, loaded, update::Entered::Continued) {
        Ok(ended) => ended,
        Err(failure) => {
            let mut members = Map::new();
            add_next(
                &mut members,
                "resume",
                json!(["op", "resume", operation_id]),
            );
            add_next(&mut members, "undo", json!(["undo", operation_id]));
            return Ok(composite_exit(context, steps, failure, members));
        }
    };
    if stops(&ended) {
        return Ok(stopped(context, steps, ended));
    }
    let translated = module_answer(context, ended.clone());
    let mut result = translated.members;
    let mut paused = None;
    let last = if live {
        let evidence = instance_change::applied(context.host, paths, &operation_id);
        paused = runner_change::paused_tasks(&evidence);
        result.insert("evidence".to_owned(), evidence);
        "apply"
    } else {
        "swap"
    };
    steps.push(step(last, &translated.outcome, Value::Object(result)));
    let mut members = composed.members.clone();
    members.insert(
        "backup".to_owned(),
        ended.members.get("backup").cloned().unwrap_or(Value::Null),
    );
    members.insert("runtime_running".to_owned(), Value::Bool(live));
    members.insert("applied".to_owned(), Value::Bool(live && !already));
    members.insert(runner_change::ALSO.to_owned(), also);
    if let Some(paused) = paused {
        members.insert(runner_change::PAUSED_TASKS.to_owned(), paused);
    }
    external_runner::with_warnings(&mut members, &warnings);
    let done = install::done(command)
        .install_operation_id(operation_id)
        .installation_changed(true)
        .external_runner(composed.runner.clone())
        .link(CauseRelation::Related, ended.outcome);
    Ok(composite_exit(context, steps, done, members))
}

/// Workflow #421 INST-5: what the pause of the added instance did: its step's outcome and result,
/// and the refusal that ends the command when the instance could not be paused. #480 PG-2c fix
/// round 2 (item 10): `stands` when the refusal is a pause the Runtime answered before the instance
/// was quiet, which stands: no pause by hand is named then.
struct PausedAdded {
    outcome: Outcome,
    result: Value,
    refusal: Option<Outcome>,
    stands: bool,
}

/// Workflow #421 INST-5 fix 1: the result of the step `pause_added`: the alias, the reason the
/// instance was paused with (or already shows), the name type as the hold's records keep a reason
/// (`install::hold`), whether this step set the pause, and what kept it from being set or what its
/// drain did.
#[derive(Serialize)]
struct PauseAddedResult<'a> {
    alias: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a SchedulingPauseReason>,
    set: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    registered: Option<bool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    already_paused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    drained: Option<Drained>,
    /// #480 PG-2c fix round 2 (item 10): the Runtime answered the pause before the instance was
    /// quiet (`scheduling_hold_not_quiet`): it was set and stands (`set` true), and its drain is
    /// not known.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    not_quiet: bool,
    /// Workflow #479 INST-H: the hold's own pause of the changed instance was lifted first, while
    /// the hold's global pause held it, so that its own pause takes its place.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    from_hold: bool,
}

impl<'a> PauseAddedResult<'a> {
    /// The pause of `alias` not set, with `reason` when it is known.
    fn unset(alias: &'a str, reason: Option<&'a SchedulingPauseReason>) -> Self {
        Self {
            alias,
            reason,
            set: false,
            runtime: None,
            registered: None,
            already_paused: false,
            drained: None,
            not_quiet: false,
            from_hold: false,
        }
    }

    fn value(&self) -> Value {
        hold::record_value(self)
    }
}

/// Workflow #421 INST-5 (the coordinator's ruling of 11-11): the added instance paused with its
/// own reason (`instance.added`) on the Runtime that started with it, drained as every pause is,
/// before the hold is handed back; one already paused (by anyone) is left as it is. Not
/// registered by the running Runtime, no Runtime answering, or the pause refused: the refusal
/// `post_check_failed` (`alias`, `count` 1), the failure as its cause. Workflow #479 INST-H: the
/// instance `adding` names, paused with its reason as the command `adding.command`; an instance the
/// Runtime registered before (`instance device`) that shows the hold's own pause (`held_by`, the
/// hold's reason) has that pause lifted first, while the hold's global pause holds every instance,
/// and is then paused with its own reason, so the release, which hands back only the hold's
/// pauses, leaves it paused (`from_hold`; a lift the Runtime refuses fails the step as a refused
/// pause does, and one it answers by holding the instance again leaves that pause).
fn pause_own(
    context: &Context<'_>,
    loaded: &Loaded,
    adding: &Adding,
    held_by: Option<&SchedulingPauseReason>,
) -> PausedAdded {
    let command = adding.command;
    let alias = adding.alias.as_str();
    let failed = |cause: Option<Outcome>, result: Value| {
        let refusal = install::refusal(command, InstallRefusal::PostCheckFailed)
            .alias(alias.to_owned())
            .count(1_u32);
        let refusal = match cause {
            Some(cause) => refusal.joined(CauseRelation::CausedBy, cause),
            None => refusal,
        };
        PausedAdded {
            outcome: refusal.clone(),
            result,
            refusal: Some(refusal),
            stands: false,
        }
    };
    let reason = &adding.reason;
    let unset = PauseAddedResult::unset(alias, Some(reason));
    let runtime = context.host.runtime();
    let seen = match runtime.status(&loaded.state_root) {
        Ok(Some(seen)) => seen,
        Ok(None) => {
            let result = PauseAddedResult {
                runtime: Some("not_running"),
                ..unset
            };
            return failed(None, result.value());
        }
        Err(cause) => {
            let result = PauseAddedResult {
                runtime: Some("status_unreadable"),
                ..unset
            };
            return failed(Some(cause), result.value());
        }
    };
    let Some(instance) = seen.instance(alias) else {
        let result = PauseAddedResult {
            registered: Some(false),
            ..unset
        };
        return failed(None, result.value());
    };
    let mut from_hold = false;
    if let Some(pause) = &instance.pause {
        // Workflow #479 INST-H: the hold's own pause of an instance registered before is handed
        // over; any other pause is left as it is. PAUSE-EXPIRY fix round 2 (the coordinator's
        // rule: a configuration commit that restarts the Runtime borrows a pause with a deadline):
        // another party's pause with a deadline too, as one without a deadline is.
        let hold_owned = adding.registered && held_by == Some(&pause.reason);
        let lifted = hold_owned
            && match runtime.resume(&loaded.state_root, alias, &seen.owner_epoch, pause.revision) {
                Ok(Resumed::Lifted(_)) => true,
                Ok(Resumed::HeldAgain { .. }) => false,
                Err(cause) => {
                    let result = PauseAddedResult {
                        from_hold: true,
                        ..unset
                    };
                    return failed(Some(cause.into_outcome()), result.value());
                }
            };
        if !lifted {
            let result = PauseAddedResult {
                already_paused: true,
                ..PauseAddedResult::unset(alias, Some(&pause.reason))
            };
            return PausedAdded {
                outcome: install::done(command).alias(alias.to_owned()),
                result: result.value(),
                refusal: None,
                stands: false,
            };
        }
        from_hold = true;
    }
    match runtime.pause(
        &loaded.state_root,
        alias,
        reason,
        loaded.settings.stop_drain_timeout_ms,
    ) {
        Ok(drained) => {
            let result = PauseAddedResult {
                set: true,
                drained: Some(drained),
                from_hold,
                ..unset
            };
            PausedAdded {
                outcome: install::done(command).alias(alias.to_owned()),
                result: result.value(),
                refusal: None,
                stands: false,
            }
        }
        // #480 PG-2c fix round 2 (item 10): the Runtime answered the pause before the instance
        // was quiet: the pause was set and stands (`set`, `not_quiet`), and the refusal's cause is
        // `scheduling_hold_not_quiet`; a pause by hand would only answer
        // `scheduling_already_paused`, so none is named (`stands`).
        Err(PauseFailed::Stands(cause)) => {
            let result = PauseAddedResult {
                set: true,
                not_quiet: true,
                from_hold,
                ..unset
            };
            PausedAdded {
                stands: true,
                ..failed(Some(cause), result.value())
            }
        }
        Err(PauseFailed::Failed(cause) | PauseFailed::Unanswered(cause)) => {
            let result = PauseAddedResult { from_hold, ..unset };
            failed(Some(cause), result.value())
        }
    }
}

/// Workflow #421 INST-5: a way to pause the added instance by hand, with the instance's own
/// reason. Workflow #434 LAB-7: the Lab's core `pause <alias> --reason <r>`, where it was the core
/// `pause` as actingctl ran it. Workflow #479 INST-H: the instance and the reason of `adding`.
fn pause_form(adding: &Adding) -> Value {
    json!(["pause", adding.alias, "--reason", adding.reason.as_str()])
}

/// One more `next` form of an answer's members.
fn add_next(members: &mut Map<String, Value>, name: &str, form: Value) {
    let next = members
        .entry("next".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(next) = next {
        next.insert(name.to_owned(), form);
    }
}

/// `place <bundle.zip> [--sums <file>] [--facts <file>] [--plan] [--authorization <reference>]
/// [--enables <package_id>]…` (`crate::install::place`): the plan, the hold of the instances
/// bound to the bundle's game, the placement, the checks, the release, and the schedule read
/// after it; with no Runtime answering (Workflow #453 S6), the plan and [`place_cold`]. Workflow
/// #463 S3-2: a plan that changes something is placed only under the authorization it names
/// (`place::authorize`), judged once, after the plan and before the choice of the path, so before
/// the hold, any pause and any write, with a Runtime and without one; `--plan` and a plan that
/// changes nothing read neither parameter. C2 (the coordinator's ruling of 12-08 on the Lab's
/// gaps, second slice): `[--check]`, only the checks of a bundle already in place
/// ([`place_check`]); with `--plan` it is `actingctl_usage_invalid` (`conflicting`, `--check`)
/// before anything is read.
fn place(context: &Context<'_>, params: Params<'_>) -> Exit {
    const PLACE: InstallLocation = InstallLocation::PackPlace;
    let bundle = text(params, "bundle")
        .map(PathBuf::from)
        .unwrap_or_default();
    let sums = text(params, "sums").map(PathBuf::from);
    let facts = text(params, "facts").map(PathBuf::from);
    let plan_only = switch(params, "plan");
    let check_only = switch(params, "check");
    let authorization = params.get("authorization");
    let enables = params.get("enables");
    if plan_only && check_only {
        return cli_line::failure(
            &cli_line::usage_invalid(Some(CHECK_FLAG), ArgumentProblem::Conflicting),
            None,
        );
    }
    let run = || -> Result<Exit, Outcome> {
        let paths = context.paths(PLACE)?;
        let loaded = plan::load(&paths, PLACE)?;
        let placement = place::plan(context.host, &paths, &loaded, &bundle, sums.as_deref())?;
        let facts = match &facts {
            Some(path) => Some(
                files::read_json::<Value>(path)
                    .map_err(|cause| install::unusable("--facts").caused_by(cause))?,
            ),
            None => None,
        };
        let seen = context
            .host
            .runtime()
            .status(&loaded.state_root)
            .map_err(|cause| {
                install::refusal(PLACE, InstallRefusal::ProcessesUnreadable)
                    .joined(CauseRelation::CausedBy, cause)
            })?;
        let bound = seen
            .as_ref()
            .map(|seen| {
                seen.instances
                    .iter()
                    .filter(|instance| instance.game.as_deref() == Some(placement.game.as_str()))
                    .map(|instance| instance.alias.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut members = Map::new();
        members.insert("plan".to_owned(), placement.value());
        members.insert("instances".to_owned(), json!(bound));
        members.insert("facts".to_owned(), facts.unwrap_or(Value::Null));
        let mut steps = vec![step(
            "plan",
            &install::done(PLACE).plan_id(placement.id.clone()),
            placement.value(),
        )];
        // C2: only the checks, nothing held, journalled or written.
        if check_only {
            return Ok(place_check(
                context,
                &paths,
                &loaded,
                &placement,
                seen.is_some(),
                steps,
                members,
            ));
        }
        if plan_only || placement.changes().next().is_none() {
            let done = install::done(PLACE)
                .plan_id(placement.id.clone())
                .game(placement.game.clone())
                .installation_changed(false);
            return Ok(composite_exit(context, steps, done, members));
        }
        // Workflow #463 S3-2: the authorization and the packages it enables, refused here, before
        // the path is chosen: nothing below has run yet on either path.
        let authorized = match place::authorize(&placement, authorization, enables) {
            Ok(authorized) => authorized,
            Err(refused) => return Ok(refused),
        };
        // Workflow #453 S6: with no Runtime answering, the placement without a hold.
        if seen.is_none() {
            return place_cold(
                context,
                &paths,
                &loaded,
                &placement,
                &authorized,
                steps,
                members,
            );
        }
        let _lock = WriterLock::take(&paths, loaded.settings.lock_wait_ms, PLACE)?;
        journal::refuse_unfinished(PLACE, &paths)?;
        let hold = HoldInputs {
            reason: hold_reason(context, "place")?,
            known: std::collections::BTreeMap::new(),
            only: Some(bound.clone()),
            global: false,
        };
        // PAUSE-EXPIRY fix round 2: a placement whose instances another party holds with a
        // deadline is refused before anything is recorded or paused (`Refuse`): the pause would
        // end in the middle of the placement.
        let begun: HoldStart = match deploy::hold_start(
            context.host,
            &paths,
            &loaded,
            PLACE,
            &hold,
            false,
            &[],
            context.face(),
            DeadlinePauses::Refuse,
        )? {
            Ok(begun) => begun,
            Err(answer) => return Ok(stopped(context, steps, answer)),
        };
        // LAB-3 fix 1 (Fail Loud): the composition check after the placement compares with this
        // read; one that fails refuses before anything is paused.
        let catalog_before = context
            .host
            .runtime()
            .catalog_hash(&loaded.state_root)
            .map_err(|cause| {
                install::refusal(PLACE, InstallRefusal::RuntimeNotRunning)
                    .path(&loaded.state_root)
                    .joined(CauseRelation::CausedBy, cause)
            })?;
        let operation = place::open(
            context.host,
            &paths,
            &loaded,
            &place::Begun {
                placement: &placement,
                hold: &begun,
                catalog_before,
                initiator: Some(context.initiator),
                bound: &bound,
                authorized: &authorized,
            },
        )?;
        let operation_id = operation.id().to_owned();
        let placed = match update::run(operation, &loaded, update::Entered::Continued) {
            Ok(placed) => placed,
            // C3 (the coordinator's ruling of 12-08 on the Lab's gaps): the items placed and
            // checked, the release of the hold owed (`place::release_waiting`): the operation stays
            // unfinished, and the answer says what was placed, checked and handed back, the hold
            // kept on the instances owed, and `next` names `op resume` of it (`place::owed`).
            Err(failure) => {
                let Some((result, owed)) = place::owed(context.host, &paths, &operation_id) else {
                    return Err(failure);
                };
                steps.push(step("place", &failure, result));
                members.extend(owed);
                return Ok(composite_exit(context, steps, failure, members));
            }
        };
        if stops(&placed) {
            // C3 fix round 1 (the coordinator's ruling on the review of C3, S3): a release that
            // refused once the items were placed and checked (no Runtime answered during its wait:
            // `runtime_not_running`, the hold kept) still says what was placed and checked.
            if let Some(result) = place::placed_before_release(context.host, &paths, &operation_id)
            {
                steps.push(step("place", &placed.outcome, result));
            }
            return Ok(stopped(context, steps, placed));
        }
        steps.push(answer_step(context, "place", &placed));
        // The schedule after the resume: the planner's catalog, and its rows of the held
        // instances.
        let runtime = context.host.runtime();
        let schedule = match (
            runtime.catalog_hash(&loaded.state_root),
            runtime.plan(&loaded.state_root),
        ) {
            (Ok(catalog), Ok(plan)) => json!({
                "catalog_hash": catalog,
                "instances": plan
                    .instances
                    .iter()
                    .filter(|row| begun.held.contains(&row.alias))
                    .collect::<Vec<_>>(),
            }),
            (Err(failure), _) | (_, Err(failure)) => {
                json!({"failure": cli_line::warning(&failure)})
            }
        };
        steps.push(step("schedule", &install::done(PLACE), schedule));
        let done = install::done(PLACE)
            .install_operation_id(operation_id)
            .game(placement.game.clone())
            .installation_changed(true)
            .link(CauseRelation::Related, placed.outcome);
        Ok(composite_exit(context, steps, done, members))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// C2: the switch of `place` that only checks.
const CHECK_FLAG: &str = "--check";

/// C2 (the coordinator's ruling of 12-08 on the Lab's gaps, second slice): `place --check`, the
/// checks after a placement of a bundle already in place, without placing it. A plan that changes
/// something (an item `new`, `replace` or `retire`) is `actingctl_usage_invalid` (`unusable`,
/// `<bundle>`; `--check` until fix round 1) beside the plan, before anything else is read: the
/// bundle is not the one in place.
/// Otherwise the rows of `place::check_in_place` over the game root as it is, a Runtime `running`
/// or not, with no writer lock, no journal, no hold and no write, as a step `check` (`{game,
/// checks, failed}`); a failed row ends the command `post_check_failed` (`count` the rows failed,
/// `game`) with those rows also as `checks`, nothing to undo and no hold to release; else
/// `install_command_done` with `installation_changed` false; either top with the rows' caveats as
/// notes (fix round 1: `check_not_evaluated` when a row is `not_evaluated`). The authorization and
/// `--enables` are not read: nothing is placed.
fn place_check(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    placement: &place::Placement,
    running: bool,
    mut steps: Vec<Value>,
    mut members: Map<String, Value>,
) -> Exit {
    const PLACE: InstallLocation = InstallLocation::PackPlace;
    // Fix round 1: what cannot be used is the bundle, which is not the one in place.
    if placement.changes().next().is_some() {
        return composite_exit(context, steps, install::unusable("<bundle>"), members);
    }
    let checked = place::check_in_place(context.host, paths, loaded, placement, running);
    let top = if checked.failed == 0 {
        install::done(PLACE)
            .plan_id(placement.id.clone())
            .game(placement.game.clone())
            .installation_changed(false)
    } else {
        install::refusal(PLACE, InstallRefusal::PostCheckFailed)
            .count(checked.failed)
            .game(placement.game.clone())
    };
    let top = plan::with_notes(top, &checked.notes);
    steps.push(step("check", &top, checked.evidence.clone()));
    if checked.failed > 0 {
        members.insert("checks".to_owned(), checked.evidence);
    }
    composite_exit(context, steps, top, members)
}

/// Workflow #453 S6: `place` while no Runtime answers. Under the writer lock, with no operation
/// unfinished, the stopped rule the update applies after its close and the installer's start
/// before it spawns (`launch::refuse_running`: the state root's owner lock held refuses
/// `owner_lock_held`, an actingd running under the root `runtime_running`, a probe that cannot
/// decide `processes_unreadable`), then one `pack_place` operation without a hold
/// (`crate::install::place::open_cold`): the items placed and the checks after the placement; no
/// pause, no release and no schedule read after it. While it is unfinished the watchdog stands
/// aside (`pack_place` is off row 7a″'s pass list), so no Runtime starts on a half-placed game
/// root. Fix 1: its `next` names the start (`composition_at_start`, the module's `up`): the
/// composition the placed game root gives is judged only by the Runtime's workbench, never by the
/// checks of a placement with no Runtime. Fix 2: the workbench composes the games of the
/// configured instances only, so with none the configuration binds to the game
/// (`place::configured_bound`, the journal's `bound`) the hint is
/// `composition_at_start_once_bound`: the composition is first judged at the first start after an
/// instance is bound to the game. Workflow #463 S3-2: `authorized`, judged by [`place`] before
/// this path was chosen, is journalled as with a Runtime.
fn place_cold(
    context: &Context<'_>,
    paths: &Paths,
    loaded: &Loaded,
    placement: &place::Placement,
    authorized: &place::Authorized,
    mut steps: Vec<Value>,
    mut members: Map<String, Value>,
) -> Result<Exit, Outcome> {
    const PLACE: InstallLocation = InstallLocation::PackPlace;
    let _lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, PLACE)?;
    journal::refuse_unfinished(PLACE, paths)?;
    crate::install::launch::refuse_running(context.host, paths, &loaded.state_root, PLACE)?;
    let operation = place::open_cold(
        context.host,
        paths,
        loaded,
        placement,
        authorized,
        Some(context.initiator),
    )?;
    let operation_id = operation.id().to_owned();
    let placed = update::run(operation, loaded, update::Entered::Continued)?;
    if stops(&placed) {
        return Ok(stopped(context, steps, placed));
    }
    steps.push(answer_step(context, "place", &placed));
    // Fix 2: a start composes only the games of the configured instances, so with none bound to
    // the game the hint waits for one.
    let hint = if place::configured_bound(&loaded.config, &placement.game).is_empty() {
        "composition_at_start_once_bound"
    } else {
        "composition_at_start"
    };
    add_next(
        &mut members,
        hint,
        json!(["install", "start", "--root", paths.plain]),
    );
    let done = install::done(PLACE)
        .install_operation_id(operation_id)
        .game(placement.game.clone())
        .installation_changed(true)
        .link(CauseRelation::Related, placed.outcome);
    Ok(composite_exit(context, steps, done, members))
}

/// The configuration of the root, read, with its `install` section.
fn configuration(
    context: &Context<'_>,
    operation: InstallLocation,
) -> Result<
    (
        Value,
        actingcommand_runtime_config::install::InstallSettings,
    ),
    Outcome,
> {
    let config = &context.location.config;
    let unreadable = |cause: Outcome| {
        install::refusal(operation, InstallRefusal::ConfigUnreadable)
            .path(config)
            .caused_by(cause)
    };
    let value = files::read_json::<Value>(config).map_err(unreadable)?;
    let settings = actingcommand_runtime_config::install::settings(&value).map_err(|failure| {
        install::refusal(operation, InstallRefusal::InstallSectionInvalid)
            .path(config)
            .caused_by(failure.outcome())
    })?;
    Ok((value, settings))
}

/// #285 S2: what an `unlock` that did not end done leaves, as members of its answer. `owner_lock` is
/// the owner lock as it is now (`locked`, `unlocked` or `missing`; `null` when the journal could not
/// be read, with that failure as `owner_journal_unread`). `released` is whether the owner journal
/// holds the release: `true` when actingd reported that this unlock wrote it (`appended`), else what
/// the journal's last record says. That an unlock wrote nothing is never `false` by itself: one before
/// it, left running at its deadline, may have released the owner already (this one is then refused as
/// not required, or for the lock that one still holds). Nobody can read the journal while the lock is
/// held: `null` then, for the release is written first and the command goes on holding the lock.
fn owner_after_unlock(members: &mut Map<String, Value>, state_root: &Path, appended: bool) {
    use crate::watchdog::decide::{Journal, OwnerLock};
    const CONFIRMED_CLOSED: &str = "confirmed_closed";
    let (lock, recorded, unread) = match crate::watchdog::observe::owner_journal(state_root) {
        Ok((OwnerLock::Missing, _)) => (Some(OwnerLock::Missing), Some(false), None),
        Ok((lock, Journal::Record { record, .. })) => (
            Some(lock),
            Some(record.resource_disposition.as_deref() == Some(CONFIRMED_CLOSED)),
            None,
        ),
        Ok((lock, Journal::Absent)) => (Some(lock), None, None),
        Ok((lock, Journal::Unrecognised { failure })) => (Some(lock), None, Some(failure)),
        Err(failure) => (None, None, Some(failure)),
    };
    let released = if appended { Some(true) } else { recorded };
    members.insert("released".to_owned(), json!(released));
    members.insert("owner_lock".to_owned(), json!(lock.map(OwnerLock::as_str)));
    if let Some(failure) = unread {
        members.insert(
            "owner_journal_unread".to_owned(),
            cli_line::warning(&failure),
        );
    }
}

/// `unlock`: actingd's `unlock-owner` for the root's state root, run from the live build, with
/// the initiator as `--actor` (§5: the caller passes no confirmation; since Workflow #434 LAB-7
/// actingd's `unlock-owner` takes none either, running it is the confirmation). actingd's report
/// is the answer. #285 S2: an unlock that is not done also says whether the owner was released all
/// the same and whether its lock is still held ([`owner_after_unlock`]): actingd records the release
/// before it writes the ledger, so an unlock can fail or outlast this command's wait with the release
/// standing. No report from actingd is `install_command_refused` with `install_refusal`
/// `unlock_unanswered` and the state root as `path`: the child's failure its cause, or, for a child
/// still running at `install.child.check_config_timeout_ms`, which is left running, its `pid` and
/// that key.
fn unlock(context: &Context<'_>) -> Exit {
    const UNLOCK: InstallLocation = InstallLocation::Unlock;
    let state_root = &context.location.state_root;
    let unanswered = || install::refusal(UNLOCK, InstallRefusal::UnlockUnanswered).path(state_root);
    let run = || -> Result<Exit, Outcome> {
        let (_, settings) = configuration(context, UNLOCK)?;
        let program = context
            .location
            .root
            .join(Half::Runtime.dir())
            .join(programs::DAEMON);
        let config = context.location.config.to_string_lossy().into_owned();
        let ran = programs::run(
            context.host,
            &program,
            &[
                "unlock-owner",
                "--config",
                config.as_str(),
                "--actor",
                context.initiator.as_str(),
            ],
            Deadline::check_config(&settings),
        );
        let members_of = |report: Value| {
            let mut members = Map::new();
            members.insert("report".to_owned(), report);
            members.insert(
                "actor".to_owned(),
                Value::String(context.initiator.as_str().to_owned()),
            );
            members
        };
        let ran = match ran {
            Ok(ran) => ran,
            Err(failure) => {
                let mut members = members_of(Value::Null);
                owner_after_unlock(&mut members, state_root, false);
                let refused = failure.onto(unanswered());
                return Ok(cli_line::receipt(members, &refused, true));
            }
        };
        let report = serde_json::from_slice::<Value>(files::without_bom(&ran.stdout)).ok();
        let reported = report
            .as_ref()
            .and_then(|report| {
                serde_json::from_value::<OutcomeEnvelope>(report["outcome"].clone()).ok()
            })
            .map(OutcomeEnvelope::into_outcome);
        let appended = report
            .as_ref()
            .is_some_and(|report| report["journal_appended"] == true);
        let mut members = members_of(report.unwrap_or(Value::Null));
        Ok(match (ran.exit_code, reported) {
            (Some(0), Some(reported)) => cli_line::success(
                members,
                &install::done(UNLOCK)
                    .installation_changed(true)
                    .link(CauseRelation::Related, reported),
            ),
            (_, Some(reported)) => {
                owner_after_unlock(&mut members, state_root, appended);
                cli_line::receipt(members, &reported, true)
            }
            (_, None) => {
                owner_after_unlock(&mut members, state_root, appended);
                let refused = unanswered().joined(CauseRelation::CausedBy, programs::exited(&ran));
                cli_line::receipt(members, &refused, true)
            }
        })
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Workflow #453 S12: the switch of `state-root claim` that renews an identity that cannot be read.
const NEW_IDENTITY: &str = "new_identity";

/// Workflow #453 S12 (`contracts/state-root-installation.md`, "Handing a state root over";
/// `contracts/install-cli.md`, "The Lab's rescue module"): `state-root claim [--new-identity]`, the
/// live build's `actingd claim-state-root --config <the root's configuration> --actor <initiator>`
/// (and `--new-identity` when given), as `unlock` runs `unlock-owner`, within
/// `install.child.check_config_timeout_ms`, and only while the Runtime is stopped by the update
/// path's stopped rule (`launch::refuse_running`: the state root's owner lock held refuses
/// `owner_lock_held`, an actingd running under the root `runtime_running`, a probe that cannot
/// decide `processes_unreadable`). A completed claim is `install_command_done` (operation
/// `install_state_root_claim`, `installation_changed` as actingd's `changed`, actingd's outcome its
/// `related` link) with actingd's report as `report`, the initiator as `actor` and, when a record
/// was replaced, its claim time as `previous {claimed_at_unix_ms}` (when it could be read) and the
/// note `install_caveat_noted` `fingerprints_discontinuous` with the kept record as `path` (fix
/// round 1: also when a record was written beside an old record an earlier hand-over kept, the
/// newest such record as `path`): the ledger's records that carry
/// fingerprints were made with the salt of the configuration that wrote them, and the command
/// cannot know whether this configuration's salt is the same. actingd's refusal is the answer as
/// `unlock`'s is; no report from actingd is `install_command_refused` with `install_refusal`
/// `state_root_claim_unanswered`.
fn state_root_claim(context: &Context<'_>, params: Params<'_>) -> Exit {
    const CLAIM: InstallLocation = InstallLocation::StateRootClaim;
    let state_root = &context.location.state_root;
    let unanswered = || install::refusal(CLAIM, InstallRefusal::StateRootClaimUnanswered);
    let run = || -> Result<Exit, Outcome> {
        let (_, settings) = configuration(context, CLAIM)?;
        let paths = context.paths(CLAIM)?;
        crate::install::launch::refuse_running(context.host, &paths, state_root, CLAIM)?;
        let program = context
            .location
            .root
            .join(Half::Runtime.dir())
            .join(programs::DAEMON);
        let config = context.location.config.to_string_lossy().into_owned();
        let mut arguments = vec![
            "claim-state-root",
            "--config",
            config.as_str(),
            "--actor",
            context.initiator.as_str(),
        ];
        if switch(params, NEW_IDENTITY) {
            arguments.push("--new-identity");
        }
        let ran = programs::run(
            context.host,
            &program,
            &arguments,
            Deadline::check_config(&settings),
        )
        .map_err(|failure| failure.onto(unanswered().path(state_root)))?;
        let report = serde_json::from_slice::<Value>(files::without_bom(&ran.stdout)).ok();
        let Some(reported) = report
            .as_ref()
            .and_then(|report| {
                serde_json::from_value::<OutcomeEnvelope>(report["outcome"].clone()).ok()
            })
            .map(OutcomeEnvelope::into_outcome)
        else {
            return Err(unanswered()
                .path(state_root)
                .caused_by(programs::exited(&ran)));
        };
        let report = report.unwrap_or(Value::Null);
        let mut members = Map::new();
        members.insert(
            "actor".to_owned(),
            Value::String(context.initiator.as_str().to_owned()),
        );
        if ran.exit_code != Some(0) || reported.category() > Category::Info {
            members.insert("report".to_owned(), report);
            return Ok(cli_line::receipt(members, &reported, true));
        }
        // The caveat's record: the one this command set aside (`replaced`), or (fix round 1,
        // ruling 3) the kept one an earlier hand-over left beside a record written now.
        let kept_record = report["kept_record"].as_str().map(PathBuf::from);
        let caveat_about = match (report["record"].as_str(), kept_record) {
            (Some("replaced"), kept) => Some(kept.unwrap_or_else(|| state_root.clone())),
            (Some("written"), Some(kept)) => Some(kept),
            _ => None,
        };
        let mut done = install::done(CLAIM)
            .path(state_root)
            .installation_changed(report["changed"].as_bool().unwrap_or(true))
            .link(CauseRelation::Related, reported);
        if let Some(kept) = caveat_about {
            done = done.link(
                CauseRelation::Note,
                install::caveat(CLAIM, InstallCaveat::FingerprintsDiscontinuous).path(&kept),
            );
        }
        if let Some(previous) = report
            .get("previous")
            .filter(|previous| previous.is_object())
        {
            members.insert("previous".to_owned(), previous.clone());
        }
        members.insert("report".to_owned(), report);
        Ok(cli_line::success(members, &done))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Only the direct diagnostic projects this pair. Older builds and checks made without
/// the requested install root provide no evidence, even if the configuration passed.
fn adb_usage(checked: &programs::Checked) -> Option<Value> {
    if !checked.install_root || !checked.passed() {
        return None;
    }
    let report = &checked.report;
    let usage = report.get("adb_usage")?.as_object()?;
    let count = usize::try_from(usage.get("instance_count")?.as_u64()?).ok()?;
    let aliases = usage.get("other_aliases")?.as_array()?;
    let instances = report["instances"].as_array()?;
    if usage.len() != 2
        || aliases.len() > count
        || report["instance_count"].as_u64()? != instances.len() as u64
        || report["adb_default"]["path"].as_str()?.is_empty()
    {
        return None;
    }
    match report["adb_default"]["state"].as_str()? {
        "ok" => {}
        "missing" | "sha256_mismatch" if count == aliases.len() => {}
        _ => return None,
    }
    let mut registered = BTreeMap::new();
    for instance in instances {
        let alias = instance["alias"].as_str()?;
        actingcommand_contract::validate_instance_alias(alias).ok()?;
        let device = match instance["mode"].as_str()? {
            "device_registry" => true,
            "fixture_simulation" => false,
            _ => return None,
        };
        if registered.insert(alias, device).is_some() {
            return None;
        }
    }
    // iOS handsets have registry entries but no adb. Their system is always explicit.
    let ios = report["config_manifest"]["parameters"]
        .as_array()?
        .iter()
        .filter(|row| {
            row["key"]
                .as_str()
                .is_some_and(|key| key.starts_with("instance.") && key.ends_with(".device_system"))
                && row["value"]["value"] == "ios"
        })
        .count();
    let devices = registered.values().filter(|&&device| device).count();
    if devices.checked_sub(ios)? != count {
        return None;
    }
    for other in aliases {
        let alias = other.as_str()?;
        if alias.contains(['/', '\\']) || registered.remove(alias) != Some(true) {
            return None;
        }
    }
    Some(json!({"instance_count": count, "other_aliases": aliases}))
}

/// `check-config [<file>]`: the live build's check-config of `file`, or of the root's
/// configuration, judged as the root's (`--install-root`).
fn check_config(context: &Context<'_>, params: Params<'_>) -> Exit {
    const CHECK: InstallLocation = InstallLocation::CheckConfig;
    let run = || -> Result<Exit, Outcome> {
        let (_, settings) = configuration(context, CHECK)?;
        let file = text(params, "file")
            .map(PathBuf::from)
            .unwrap_or_else(|| context.location.config.clone());
        let checked = programs::check_config(
            context.host,
            &context.location.root.join(Half::Runtime.dir()),
            &file,
            Some(&context.location.root),
            Deadline::check_config(&settings),
        )
        .map_err(|failure| {
            failure.onto(install::refusal(
                CHECK,
                InstallRefusal::CheckConfigUnanswered,
            ))
        })?;
        let mut members = Map::new();
        members.insert(
            "check_config".to_owned(),
            serde_json::to_value(&checked.summary).unwrap_or(Value::Null),
        );
        members.insert("install_root".to_owned(), Value::Bool(checked.install_root));
        members.insert(
            "adb_usage".to_owned(),
            adb_usage(&checked).unwrap_or(Value::Null),
        );
        Ok(if checked.passed() {
            cli_line::success(
                members,
                &install::done(CHECK)
                    .path(&file)
                    .link(CauseRelation::Related, checked.received),
            )
        } else {
            cli_line::receipt(
                members,
                &install::refusal(CHECK, InstallRefusal::ConfigRefusedByTarget)
                    .path(&file)
                    .joined(CauseRelation::CausedBy, checked.received),
                true,
            )
        })
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// `ledger verify`: the live build's `ledger-maintenance verify` of the root's configuration.
fn ledger_verify(context: &Context<'_>) -> Exit {
    const VERIFY: InstallLocation = InstallLocation::LedgerVerify;
    let run = || -> Result<Exit, Outcome> {
        let (_, settings) = configuration(context, VERIFY)?;
        programs::ledger_verify(
            context.host,
            &context.location.root.join(Half::Runtime.dir()),
            &context.location.config,
            Deadline::ledger_verify(&settings),
        )
        .map_err(|failure| {
            failure.onto(install::refusal(VERIFY, InstallRefusal::LedgerVerifyFailed))
        })?;
        Ok(cli_line::success(Map::new(), &install::done(VERIFY)))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Workflow #453 S10 (contracts/emulator-control.md, "Offline instance discovery"): `emulators`,
/// the live build's `actingd discover --config <the root's configuration> --install-root <root>`,
/// which lists this machine's emulator instances without a Runtime and writes nothing. Fix 1
/// (review): within `programs::DISCOVER_TIMEOUT_MS` (60 s, the child's own three bounds and a
/// margin), at which the child is ended, never left running where an installer or the watchdog
/// would take it for the root's Runtime. A completed discovery is `install_command_done`
/// (operation `install_emulators`, actingd's outcome as its `related` link) with actingd's report
/// as `report`; anything else is `install_command_refused` with `install_refusal`
/// `emulator_discovery_failed`: actingd's outcome (or the child's failure) as its cause, or, for a
/// child ended at the bound, `timeout_ms` the bound and no cause.
fn emulators(context: &Context<'_>) -> Exit {
    const EMULATORS: InstallLocation = InstallLocation::Emulators;
    let refused = || install::refusal(EMULATORS, InstallRefusal::EmulatorDiscoveryFailed);
    let run = || -> Result<Exit, Outcome> {
        // The configuration's usual refusals (`config_unreadable`, `install_section_invalid`)
        // come first; the bound is no key of it.
        configuration(context, EMULATORS)?;
        let discovered = programs::discover(
            context.host,
            &context.location.root.join(Half::Runtime.dir()),
            &context.location.config,
            &context.location.root,
        )
        .map_err(|undiscovered| match undiscovered {
            programs::Undiscovered::Failed(cause) => {
                refused().joined(CauseRelation::CausedBy, cause)
            }
            programs::Undiscovered::Ended => refused().timeout_ms(programs::DISCOVER_TIMEOUT_MS),
        })?;
        if !discovered.completed() {
            return Err(refused().joined(CauseRelation::CausedBy, discovered.received));
        }
        let mut members = Map::new();
        members.insert("report".to_owned(), discovered.report);
        Ok(cli_line::success(
            members,
            &install::done(EMULATORS).link(CauseRelation::Related, discovered.received),
        ))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Workflow #453 S7: the parameter of `vision manifest` that names the provider.
const PROVIDER: &str = "provider";
/// Workflow #453 S7: the configuration key that names the standard-pack root.
const STANDARD_PACKS_ROOT: &str = "standard_packs.root";
/// Workflow #453 S7 fix 2: the key of an outcome's stage, which actingd's `vision check` names
/// only where it loads, assembles and resolves the vision configuration.
const STAGE: &str = "stage";

/// Workflow #453 S7: `refusal` with a vision row's child failure: its outcome as the `caused_by`
/// link, or, for a child ended at its bound, `timeout_ms` `bound_ms` and no cause.
fn unanswered_refusal(
    refusal: Outcome,
    unanswered: programs::Unanswered,
    bound_ms: u64,
) -> Outcome {
    match unanswered {
        programs::Unanswered::Failed(cause) => refusal.joined(CauseRelation::CausedBy, cause),
        programs::Unanswered::Ended => refusal.timeout_ms(bound_ms),
    }
}

/// Workflow #453 S7 fix 1 (review): the bound a child of the row `vision check` runs within.
#[derive(Clone, Copy)]
struct ChildBound {
    /// Its own bound, or what is left of the row's limit when that is less.
    run_ms: u64,
    /// The `timeout_ms` of its refusal when it is ended there: its own bound, or the row's limit
    /// when that ran out first.
    timeout_ms: u64,
}

/// Workflow #453 S7 fix 1 (review): the bound of a child of `vision check` whose own bound is
/// `own_ms`, the row having started at `started` on the host's clock: its own, or what is left of
/// `programs::VISION_CHECK_ROW_LIMIT_MS` when that is less; the row's limit, as the refusal's
/// `timeout_ms`, when none of it is left and the child is not started.
fn child_bound(host: &dyn Host, started: u64, own_ms: u64) -> Result<ChildBound, u64> {
    let spent = host.now_unix_ms().saturating_sub(started);
    match programs::VISION_CHECK_ROW_LIMIT_MS.saturating_sub(spent) {
        0 => Err(programs::VISION_CHECK_ROW_LIMIT_MS),
        left if left < own_ms => Ok(ChildBound {
            run_ms: left,
            timeout_ms: programs::VISION_CHECK_ROW_LIMIT_MS,
        }),
        _ => Ok(ChildBound {
            run_ms: own_ms,
            timeout_ms: own_ms,
        }),
    }
}

/// Workflow #453 S7 (`contracts/vision-model-folders.md`, "The manifest"): `vision manifest
/// --provider cpu|directml`, the live build's `actingd vision manifest --provider <provider>`:
/// what a vision root of that provider must hold. It reads nothing of the root and writes nothing.
/// Within `programs::VISION_MANIFEST_TIMEOUT_MS` (30 s), at which the child is ended. An answered
/// manifest is `install_command_done` (operation `install_vision_manifest`, actingd's outcome its
/// `related` link) with actingd's manifest as `report`; anything else is `install_command_refused`
/// with `install_refusal` `vision_report_unanswered` (fix 1: the row resolves no root, so its
/// failure names none): actingd's outcome (or the child's failure) as its cause, or, for a child
/// ended at the bound, `timeout_ms` the bound and no cause. No provider, or another one, is
/// `actingctl_usage_invalid` (`--provider`).
fn vision_manifest(context: &Context<'_>, params: Params<'_>) -> Exit {
    const MANIFEST: InstallLocation = InstallLocation::VisionManifest;
    let provider = match text(params, PROVIDER) {
        Some(provider @ ("cpu" | "directml")) => provider,
        given => {
            let problem = if given.is_none() {
                ArgumentProblem::Required
            } else {
                ArgumentProblem::NotRecognised
            };
            return module_refusal(&cli_line::usage_invalid(Some("--provider"), problem));
        }
    };
    let refused = || install::refusal(MANIFEST, InstallRefusal::VisionReportUnanswered);
    let run = || -> Result<Exit, Outcome> {
        let reported = programs::vision_manifest(
            context.host,
            &context.location.root.join(Half::Runtime.dir()),
            provider,
        )
        .map_err(|unanswered| {
            unanswered_refusal(refused(), unanswered, programs::VISION_MANIFEST_TIMEOUT_MS)
        })?;
        if !reported.completed() {
            return Err(refused().joined(CauseRelation::CausedBy, reported.received));
        }
        let mut members = Map::new();
        members.insert("report".to_owned(), reported.report);
        Ok(cli_line::success(
            members,
            &install::done(MANIFEST).link(CauseRelation::Related, reported.received),
        ))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Workflow #453 S7 (`contracts/vision-model-folders.md`, "The manifest"): `vision check`. Fix 1
/// (review): first, for each game root below the configuration's `standard_packs.root`
/// ([`game_roots`]; every other entry there is named in the answer with why it is not checked),
/// the Tools' `standard-pack check` within `programs::STANDARD_PACK_CHECK_TIMEOUT_MS` (300 s);
/// then the live build's `actingd vision check --config <the root's configuration>
/// --install-root <root>`, with `--model` for each model the packs need, within
/// `programs::VISION_CHECK_TIMEOUT_MS` (160 s); each child ended at its bound, and the row within
/// `programs::VISION_CHECK_ROW_LIMIT_MS` (900 s) in all ([`child_bound`]); nothing is written.
/// The models the game roots' packs need (each check's `models`) are joined, each once with every
/// game and its packages that name it, and answered with whether a folder of its name is listed
/// (`present`; fix 2: not one actingd names `absent`) and whether its identity is the one they
/// name (`identity_matches`). The answer holds actingd's report as `report`, `standard_packs
/// {root, games, skipped}` and `required_models`. It is `install_command_done` (operation
/// `install_vision_check`, actingd's outcome its `related` link) when every manifest file is `ok`
/// and every model of the manifest and of the packs matches; else `install_caveat_noted` with `install_caveat`
/// `vision_incomplete` and `count` the files and the models, each pair of `model_ref` and
/// `model_sha256` once, that do not. Refusals: the configuration's (`config_unreadable`,
/// `install_section_invalid`); `config_unreadable` for a `standard_packs.root` that cannot be
/// listed (its path, the OS failure) or a game root's `bundle.json` whose kind cannot be read;
/// `pack_invalid` (`game`, `path`) for a game root whose check gives no models, which names the
/// root (its outcome or the child's failure as the cause, or `timeout_ms`); fix 2 (review):
/// `vision_root_unresolved` only for a refusal of actingd at a stage, which it names only where it
/// loads the configuration, assembles its `vision` section and resolves the vision root,
/// `vision_report_unanswered` for every other failure of actingd (its outcome or the child's
/// failure as the cause, or `timeout_ms`). `timeout_ms` is the bound that ran out: the child's
/// own, or the row's limit.
fn vision_check(context: &Context<'_>) -> Exit {
    const CHECK: InstallLocation = InstallLocation::VisionCheck;
    let unanswered = || install::refusal(CHECK, InstallRefusal::VisionReportUnanswered);
    let run = || -> Result<Exit, Outcome> {
        let (config, _) = configuration(context, CHECK)?;
        let started = context.host.now_unix_ms();
        let packs = standard_packs_root(context, &config);
        let listed = match &packs {
            Some(packs) => game_roots(packs, CHECK)?,
            None => GameRoots::default(),
        };
        let tools = context.location.root.join(Half::Tools.dir());
        let mut required = BTreeMap::<(String, String), Vec<Value>>::new();
        for (game, game_root) in &listed.games {
            let refused = || {
                install::refusal(CHECK, InstallRefusal::PackInvalid)
                    .game(game.clone())
                    .path(game_root)
            };
            let bound = child_bound(
                context.host,
                started,
                programs::STANDARD_PACK_CHECK_TIMEOUT_MS,
            )
            .map_err(|limit_ms| refused().timeout_ms(limit_ms))?;
            let models =
                programs::standard_pack_models(context.host, &tools, game_root, bound.run_ms)
                    .map_err(|failure| unanswered_refusal(refused(), failure, bound.timeout_ms))?;
            for model in models {
                required
                    .entry((model.model_ref, model.model_sha256))
                    .or_default()
                    .push(json!({"game": game, "packages": model.packages}));
            }
        }
        // The folders actingd computes an identity of besides the manifest's, each once.
        let asked = required
            .keys()
            .map(|(model_ref, _)| model_ref.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let bound = child_bound(context.host, started, programs::VISION_CHECK_TIMEOUT_MS)
            .map_err(|limit_ms| unanswered().timeout_ms(limit_ms))?;
        let checked = programs::vision_check(
            context.host,
            &context.location.root.join(Half::Runtime.dir()),
            &context.location.config,
            &context.location.root,
            &asked,
            bound.run_ms,
        )
        .map_err(|failure| unanswered_refusal(unanswered(), failure, bound.timeout_ms))?;
        if !checked.completed() {
            // Fix 2 (review): decided by where actingd refused, not by what the refusal is not.
            // actingd's `vision check` names a stage for a refusal only in the stages where it
            // loads the configuration, assembles its `vision` section and resolves the vision
            // root (its own locations `config_load`, `config_assemble` and `config_vision`, which
            // this crate cannot spell: the outcome guard's G5); such a refusal, and only such, is
            // a root not resolved. Every other answer names no stage (actingd's installation
            // check or slot lock, `--install-root`, its command line, its registry, an encoding
            // failure, a success with another exit) and says nothing of a root.
            let resolving = checked.received.category() != Category::Success
                && checked.received.value(STAGE).is_some();
            let refusal = if resolving {
                InstallRefusal::VisionRootUnresolved
            } else {
                InstallRefusal::VisionReportUnanswered
            };
            return Err(
                install::refusal(CHECK, refusal).joined(CauseRelation::CausedBy, checked.received)
            );
        }
        // The report's three lists: a report without one is no check report.
        let unread = |member: &str| {
            unanswered().caused_by(
                Outcome::new(ContractCode::ForeignDataError)
                    .raw_source(RawSource::Json)
                    .raw_text(format!(
                        "actingd's vision check report has no list {member}"
                    )),
            )
        };
        let checked_files = checked.report["files"]
            .as_array()
            .ok_or_else(|| unread("files"))?;
        let folders = checked.report["folders"]
            .as_array()
            .ok_or_else(|| unread("folders"))?;
        let manifest_models = checked.report["models"]
            .as_array()
            .ok_or_else(|| unread("models"))?;
        let required_models = required
            .into_iter()
            .map(|((model_ref, model_sha256), named_by)| {
                // Fix 2: a folder actingd was asked about and names `absent` is none.
                let folder = folders.iter().find(|folder| {
                    folder["model_ref"] == model_ref.as_str() && folder["absent"] != true
                });
                let identity = folder.and_then(|folder| folder["identity"].as_str());
                json!({
                    "model_ref": model_ref,
                    "model_sha256": model_sha256,
                    "games": named_by,
                    "present": folder.is_some(),
                    "identity_matches": identity == Some(model_sha256.as_str()),
                })
            })
            .collect::<Vec<_>>();
        let unmatched_models = manifest_models
            .iter()
            .chain(&required_models)
            .filter(|model| model["identity_matches"] != true)
            .map(|model| {
                (
                    model["model_ref"].to_string(),
                    model["model_sha256"].to_string(),
                )
            })
            .collect::<BTreeSet<_>>();
        let count = checked_files
            .iter()
            .filter(|file| file["state"] != "ok")
            .count()
            + unmatched_models.len();
        let mut members = Map::new();
        members.insert("report".to_owned(), checked.report.clone());
        members.insert(
            "standard_packs".to_owned(),
            json!({
                "root": packs.as_deref().map(files::plain),
                "games": listed.games.iter().map(|(game, _)| game).collect::<Vec<_>>(),
                "skipped": listed
                    .skipped
                    .iter()
                    .map(|(name, why)| json!({"name": name, "why": why}))
                    .collect::<Vec<_>>(),
            }),
        );
        members.insert("required_models".to_owned(), Value::Array(required_models));
        let top = if count == 0 {
            install::done(CHECK)
        } else {
            install::caveat(CHECK, InstallCaveat::VisionIncomplete).count(count)
        };
        Ok(cli_line::success(
            members,
            &top.link(CauseRelation::Related, checked.received),
        ))
    };
    run().unwrap_or_else(|outcome| cli_line::failure(&outcome, None))
}

/// Workflow #453 S7: `standard_packs.root` of the root's configuration `config`, a relative one
/// against the configuration file's folder, as the Runtime reads it; `None` when it names none.
fn standard_packs_root(context: &Context<'_>, config: &Value) -> Option<PathBuf> {
    let root = actingcommand_runtime_config::member(config, STANDARD_PACKS_ROOT)
        .and_then(Value::as_str)
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)?;
    Some(if root.is_absolute() {
        root
    } else {
        context
            .location
            .config
            .parent()
            .unwrap_or(&context.location.root)
            .join(root)
    })
}

/// Workflow #453 S7: what is below the standard-pack root: the game roots `vision check` checks,
/// by name, and (fix 1, review) every other entry there, by name, with why it is not checked.
#[derive(Default)]
struct GameRoots {
    games: Vec<(String, PathBuf)>,
    skipped: Vec<(String, &'static str)>,
}

/// Workflow #453 S7 fix 1: why an entry below the standard-pack root is not checked. A junction
/// or a symbolic link: the Runtime lists no game root through one.
const SKIPPED_LINK: &str = "link";
/// A folder whose name is not UTF-8 (named in the answer lossily): the Runtime lists none.
const SKIPPED_NAME_NOT_UTF8: &str = "name_not_utf8";
/// A folder without `bundle.json`: it holds no pack a Runtime runs.
const SKIPPED_NO_BUNDLE: &str = "no_bundle";
/// A file, or anything else that is not a folder.
const SKIPPED_NOT_A_FOLDER: &str = "not_a_folder";

/// Workflow #453 S7: the game roots below `packs`, by name, as the Runtime lists them: each folder
/// there (no junction or link) whose name is UTF-8 and that holds `bundle.json`. Fix 1 (review):
/// every other entry is named with why it is not checked ([`GameRoots::skipped`], by name);
/// nothing is skipped silently. None when `packs` does not exist; a root that cannot be listed is
/// `config_unreadable` with its path and the OS failure, and so is a folder whose `bundle.json`
/// cannot be told a file or not (that file as the path).
fn game_roots(packs: &Path, operation: InstallLocation) -> Result<GameRoots, Outcome> {
    let unreadable = |path: &Path, error: std::io::Error, op: IoOp| {
        install::refusal(operation, InstallRefusal::ConfigUnreadable)
            .path(path)
            .caused_by(Outcome::from_io_error(&error, op))
    };
    let entries = match std::fs::read_dir(packs) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(GameRoots::default());
        }
        Err(error) => return Err(unreadable(packs, error, IoOp::ReadDir)),
    };
    let mut listed = GameRoots::default();
    for entry in entries {
        let entry = entry.map_err(|error| unreadable(packs, error, IoOp::ReadDir))?;
        let kind = entry
            .file_type()
            .map_err(|error| unreadable(packs, error, IoOp::Metadata))?;
        let name = entry.file_name();
        let path = entry.path();
        let shown = name.to_string_lossy().into_owned();
        let why = if kind.is_symlink() {
            SKIPPED_LINK
        } else if !kind.is_dir() {
            SKIPPED_NOT_A_FOLDER
        } else if name.to_str().is_none() {
            SKIPPED_NAME_NOT_UTF8
        } else {
            let bundle = path.join("bundle.json");
            match std::fs::metadata(&bundle) {
                Ok(metadata) if metadata.is_file() => {
                    listed.games.push((shown, path));
                    continue;
                }
                Ok(_) => SKIPPED_NO_BUNDLE,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => SKIPPED_NO_BUNDLE,
                Err(error) => return Err(unreadable(bundle.as_path(), error, IoOp::Metadata)),
            }
        };
        listed.skipped.push((shown, why));
    }
    listed.games.sort();
    listed.skipped.sort();
    Ok(listed)
}

/// `watchdog install` and `watchdog uninstall`: the watchdog's own command for the root, its
/// report the answer (the developer lines it wrote before as `warnings`).
fn watchdog(context: &Context<'_>, asked: crate::watchdog::Asked) -> Exit {
    let answered = context.host.watchdog(asked, &context.location.root);
    let mut members = match answered.line {
        Some(Value::Object(members)) => members,
        _ => Map::new(),
    };
    members.remove("outcome");
    if !answered.developer_before.is_empty() {
        members.insert(
            "warnings".to_owned(),
            Value::Array(
                answered
                    .developer_before
                    .iter()
                    .map(cli_line::warning)
                    .collect(),
            ),
        );
    }
    cli_line::finish(Some(members), &answered.outcome, false, None)
}

/// Workflow #434 LAB-5G5b: `mcp plan`'s parameter that names the entry's protocol.
const ENTRY_PROTOCOL: &str = "entry_protocol";

/// Workflow #434 LAB-5G5b: `mcp plan --entry-protocol 2 [--current-build <commit>]`, the plan the
/// MCP entry's second generation asks of the module's own root
/// (`crate::install::mcp_entry::plan_g2`). Another protocol is `actingctl_usage_invalid`
/// (`--entry-protocol`, `not_recognised`), as `actingctl mcp-entry plan` refuses one other than
/// its own; the first generation's protocol is that command's.
fn mcp_plan(context: &Context<'_>, params: Params<'_>) -> Exit {
    const PLAN: InstallLocation = InstallLocation::McpEntryPlan;
    let protocol = params.get(ENTRY_PROTOCOL);
    if protocol.and_then(Value::as_u64) != Some(install::mcp_entry::ENTRY_PROTOCOL_G2) {
        let problem = match protocol {
            None => ArgumentProblem::Required,
            Some(_) => ArgumentProblem::NotRecognised,
        };
        return module_refusal(&cli_line::usage_invalid(Some("--entry-protocol"), problem));
    }
    let planned = context
        .paths(PLAN)
        .and_then(|paths| install::mcp_entry::plan_g2(&paths, text(params, "current_build")));
    line(context, planned.unwrap_or_else(Answer::new))
}

/// Workflow #434 LAB-5G5b: `mcp entries [--all]`, the entries' status files of the module's own
/// root, both generations side by side (`crate::install::mcp_entry::entries`).
fn mcp_entries(context: &Context<'_>, params: Params<'_>) -> Exit {
    let listed = context
        .paths(InstallLocation::McpEntryList)
        .and_then(|paths| install::mcp_entry::entries(&paths, switch(params, "all")));
    line(context, listed.unwrap_or_else(Answer::new))
}

/// Workflow #434 LAB-5G5b: `mcp config --client <client> [--list <modules>]`, the second
/// generation's registration snippet for the module's own root (`crate::install::mcp_config`);
/// it writes nothing.
fn mcp_config(context: &Context<'_>, params: Params<'_>) -> Exit {
    let Some(client) = text(params, "client") else {
        return module_refusal(&cli_line::usage_invalid(
            Some("--client"),
            ArgumentProblem::Required,
        ));
    };
    let list = match list_words(params) {
        Ok(list) => list,
        Err(refused) => return module_refusal(&refused),
    };
    let root = files::plain(&context.location.root);
    match install::mcp_config::snippet(&root, client, list.as_deref()) {
        Ok(answer) => line(context, answer),
        Err(refused) => module_refusal(&refused),
    }
}

/// `mcp config`'s `list`: the words of the server's `--list`, in their order; `None` when it is
/// not given. A value that is no list of strings (the table's parser gives none) is `wrong_type`.
fn list_words(params: Params<'_>) -> Result<Option<Vec<String>>, Outcome> {
    let Some(value) = params.get("list") else {
        return Ok(None);
    };
    let wrong = || cli_line::usage_invalid(Some("--list"), ArgumentProblem::WrongType);
    value
        .as_array()
        .ok_or_else(wrong)?
        .iter()
        .map(|item| item.as_str().map(str::to_owned).ok_or_else(wrong))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// The line of a refusal of the module that has no members: `{outcome}`, with the module's usage
/// as the developer text of a usage refusal.
fn module_refusal(refused: &Outcome) -> Exit {
    let usage = refused
        .is(ActingctlCode::ActingctlUsageInvalid)
        .then_some(USAGE);
    cli_line::failure(refused, usage)
}

/// `agent <sub>`: `agent-channel <sub>` with the words the row's constant `handed` gives
/// ([`agent_line`]); its answer as the command gives it (a hook prints nothing, the notice its
/// text). Workflow #434 LAB-5A: the action is `claude-hook`'s positional `action` (a further word
/// before).
fn agent(context: &Context<'_>, handed: &'static Handed, params: &Map<String, Value>) -> Answered {
    agent_channel::run(&agent_line(handed, params, &context.location.state_root))
}

/// Workflow #434 LAB-5B1b: the words after `agent-channel` the agent row `handed` gives for
/// `params`, for the state root `state_root`: its command's word, then each part in its place
/// (`claude-hook`'s action as a word; `--state-root` and the state root, which `notice` does not
/// take), then every member no part placed, in the order given, under the flag of its name
/// ([`further_flags`]). Before the slice one arm served every `agent` row and read `action` on
/// each; the rows that do not declare it no longer read it (register §1.287, "Slice LAB-5B1b").
fn agent_line(
    handed: &'static Handed,
    params: &Map<String, Value>,
    state_root: &Path,
) -> Vec<OsString> {
    let read = rescue_reads::handing(handed, params);
    let mut words = handed
        .command
        .iter()
        .map(OsString::from)
        .collect::<Vec<_>>();
    let mut placed = Vec::new();
    for part in handed.parts {
        match *part {
            Part::Param(name, Written::Word) => {
                placed.push(name);
                if let Some(value) = text(read, name) {
                    words.push(OsString::from(value));
                }
            }
            Part::StateRoot => {
                words.push(OsString::from(STATE_ROOT_FLAG));
                words.push(state_root.as_os_str().to_owned());
            }
            Part::Further => {
                words.extend(
                    further_flags(params, &placed)
                        .into_iter()
                        .map(OsString::from),
                );
            }
            // Written with `Part::Further`, in the order given; no agent row has another part.
            _ => {}
        }
    }
    words
}

/// The words after `agent-channel` of the row `agent <sub>` with `params`, for the state root
/// `state_root` ([`agent_line`], for the tests of Workflow #434 LAB-5A and LAB-5B1b).
#[cfg(test)]
pub(crate) fn agent_words(
    sub: &str,
    params: &Map<String, Value>,
    state_root: &Path,
) -> Vec<OsString> {
    let handed = rescue_reads::agent(&format!("agent {sub}"))
        .unwrap_or_else(|| panic!("agent {sub} is an agent row"));
    agent_line(handed, params, state_root)
}

/// The rescue module's answer of a row actinglab's parser gave, located from this process: the
/// root of the running program ([`actingcommand_lab_ops::locate::locate`]; since 0.12.205 three rows
/// go on where that finds none, `install::recover::location`). Since 0.12.200 a program of an A/B
/// installation is refused before any row, `new` too (`locate::refuse_ab_process`).
pub fn answer_here(name: &str, params: &Map<String, Value>, initiator: Initiator) -> Answered {
    if let Err(refused) = locate::refuse_ab_process(InstallLocation::Status) {
        return Answered::Line(cli_line::failure(&refused, None));
    }
    // Workflow #453 S4: `new` builds the root it names, so it runs wherever the program does (the
    // release's own program, before any root exists).
    if name == crate::install::new::ROW {
        return answer_new(&SystemHost::of(Some(initiator)), initiator, params);
    }
    // External runners E2: against a candidate no root is needed either (an installer checks one
    // before the root's configuration is there). A parameter the module refuses on every row is
    // refused below. External runners E3: the root's own configuration, where the program is in
    // one, is no candidate of the rows that change an entry.
    if refused_parameter(params).is_none() {
        let host = SystemHost::of(Some(initiator));
        // External runners L3: by the program's place alone, so that a root without a configuration yet
        // has its hosts too; none outside any root.
        let root = locate::program_root().ok();
        if let Some(answered) =
            against_candidate(&host, &own_configuration, root.as_deref(), name, params)
        {
            return answered;
        }
    }
    // Since 0.12.205: `undo`, `op resume` and `op status` also find the root of an operation that stopped
    // while the configuration or the manifest was away (`install::recover`).
    let host = SystemHost::of(Some(initiator));
    match locate::this_program()
        .and_then(|program| install::recover::location(&host, name, &program))
    {
        Ok(location) => answer(name, params, &location, initiator),
        Err(outcome) => Answered::Line(cli_line::failure(&outcome, None)),
    }
}

/// External runners E3 (`contracts/install-cli.md`, "Changing one external runner"): the
/// configuration of the root this program runs in, which `--config` may not name; none outside any
/// root. A root whose configuration cannot be read does not say which file that is: the
/// failure, which refuses the row, so that a file that may be the root's own is never taken for a
/// candidate. The one root without a configuration of its own is one that has none yet (by the
/// program's place alone): an installer runs its program there before the first start.
fn own_configuration() -> Result<Option<PathBuf>, Outcome> {
    let unlocated = match locate::installed_location() {
        Ok(location) => return Ok(location.map(|location| location.config)),
        Err(unlocated) => unlocated,
    };
    let root = match std::env::current_exe().and_then(std::fs::canonicalize) {
        Ok(program) => locate::root_of_place(&program)?,
        Err(_) => None,
    };
    let none_yet =
        root.is_some_and(|root| matches!(root.join(ROOT_CONFIG_FILE).try_exists(), Ok(false)));
    if none_yet { Ok(None) } else { Err(unlocated) }
}

/// Workflow #463 S3-15a (register §1.451; `contracts/install-cli.md`, "What the placements
/// enabled"): what [`placements_enabling`] answers. Fix round 1: the journals are read by
/// [`InstalledGameRoot::placements`], so that a caller can start other work between the check of
/// the root and that reading.
#[derive(Debug, Clone)]
pub enum InstalledPlacements {
    /// The game root given is not the installed game root of its game in this installation,
    /// `<standard_packs.root>\<game>` (`installed`; `None` where the configuration names no
    /// `standard_packs.root` or the root given names no game): no journal was read.
    OtherRoot { installed: Option<PathBuf> },
    /// The game root given is the installed one of its game; nothing of its journals is read yet.
    Installed(InstalledGameRoot),
}

/// Workflow #463 S3-15a fix round 1: an installation's game root that [`placements_enabling`]
/// found installed, and its game.
#[derive(Debug, Clone)]
pub struct InstalledGameRoot {
    paths: Paths,
    game: String,
}

impl InstalledGameRoot {
    /// The game of the root (its directory's name).
    pub fn game(&self) -> &str {
        &self.game
    }

    /// Every journal of the installation by the journal's own reader, and per package id the
    /// newest `pack_place` operation of the game that finished with its items placed, was neither
    /// undone nor rolled back and names the package in its input `enabled`
    /// (`crate::install::place`, `enabling`). An operations folder that cannot be listed is its
    /// listing's failure; a journal that cannot be read is named and hides none of the others. It
    /// writes nothing, starts nothing and asks no Runtime.
    pub fn placements(&self) -> Result<EnablingPlacements, Outcome> {
        let read = place::enabling(&SystemHost::of(None), &self.paths, &self.game)?;
        Ok(EnablingPlacements {
            operations_read: read.read,
            operations_unread: read.unread,
            enabled_by: read
                .by_package
                .into_iter()
                .map(|(package_id, by)| {
                    (
                        package_id,
                        EnablingPlacement {
                            reference: by.reference,
                            initiator: by.initiator.map(|initiator| initiator.as_str().to_owned()),
                            at_unix_ms: by.at_unix_ms,
                            operation_id: by.operation_id,
                        },
                    )
                })
                .collect(),
        })
    }
}

/// Workflow #463 S3-15a: the placement journals of an installation, read for one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnablingPlacements {
    /// How many operation journals were read, of any kind.
    pub operations_read: usize,
    /// The ids of the operations whose journal could not be read, oldest first.
    pub operations_unread: Vec<String>,
    /// Per package id, the placement that last enabled it.
    pub enabled_by: BTreeMap<String, EnablingPlacement>,
}

/// Workflow #463 S3-15a: one placement that enabled a package, as its `pack_place` journal records
/// it: the reference of the authorization it named, as given (`--authorization`), the initiator
/// that began it (absent where the journal names none), when it finished, and its operation id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnablingPlacement {
    pub reference: String,
    pub initiator: Option<String>,
    pub at_unix_ms: u64,
    pub operation_id: String,
}

/// Workflow #463 S3-15a (register §1.451): the one read another module makes of this module's
/// placements. For the installation `location` (located as every row of the module is,
/// [`actingcommand_lab_ops::locate`]) and the game root `game_root`: whether `game_root` is the
/// installed game root of its game (its directory's name) in this installation, as `place` finds
/// one (`standard_packs.root` of the installation's configuration, a relative one against the
/// root, and the game below it), the two compared as written, then resolved (fix round 1: by
/// `diagnose`'s one comparison of two directories); else [`InstalledPlacements::OtherRoot`]. Fix
/// round 1: no journal is read here; [`InstalledGameRoot::placements`] reads them. It writes
/// nothing, starts nothing and asks no Runtime. A root that cannot be resolved is
/// `install_command_refused` `state_invalid`, a configuration that cannot be read
/// `config_unreadable`, each of the operation `install_status`.
pub fn placements_enabling(
    location: &Location,
    game_root: &Path,
) -> Result<InstalledPlacements, Outcome> {
    const STATUS: InstallLocation = InstallLocation::Status;
    let paths = Paths::resolve(&location.root).map_err(|cause| {
        install::refusal(STATUS, InstallRefusal::StateInvalid)
            .path(&location.root)
            .caused_by(cause)
    })?;
    let config = files::read_json::<Value>(&location.config).map_err(|cause| {
        install::refusal(STATUS, InstallRefusal::ConfigUnreadable)
            .path(&location.config)
            .caused_by(cause)
    })?;
    // A root that names no game, or a configuration that names no standard-pack root (`place`
    // refuses it `pack_invalid`), places no game root this one could be.
    let Some(game) = game_root.file_name().and_then(|name| name.to_str()) else {
        return Ok(InstalledPlacements::OtherRoot { installed: None });
    };
    let Ok(packs) = place::packs_root(&paths, &config) else {
        return Ok(InstalledPlacements::OtherRoot { installed: None });
    };
    let installed = packs.join(game);
    if !same_directory(&installed, game_root) {
        return Ok(InstalledPlacements::OtherRoot {
            installed: Some(installed),
        });
    }
    Ok(InstalledPlacements::Installed(InstalledGameRoot {
        paths,
        game: game.to_owned(),
    }))
}

/// Workflow #453 S4: the row `new` (`crate::install::new`) on `host`, as `initiator`: the
/// parameters the module refuses on every row refused first, then the row read through its
/// constant; a usage refusal with the module's usage.
pub(crate) fn answer_new(
    host: &dyn Host,
    initiator: Initiator,
    params: &Map<String, Value>,
) -> Answered {
    let row = crate::install::new::ROW;
    if let Some(refused) = refused_parameter(params) {
        return Answered::Line(cli_line::failure(&refused, Some(USAGE)));
    }
    let Some(read) = rescue_reads::read_here(row, params) else {
        return Answered::Line(unknown_row(row));
    };
    Answered::Line(match crate::install::new::row(host, initiator, read) {
        Ok(answer) => install::print(answer),
        Err(refused) => module_refusal(&refused),
    })
}

/// Whether a path is the root of `location` (for the tests' fake roots).
#[cfg(test)]
pub(crate) fn location_of(root: &Path, config: &Path, state_root: &Path) -> Location {
    Location {
        root: root.to_path_buf(),
        config: config.to_path_buf(),
        state_root: state_root.to_path_buf(),
    }
}

/// Test builds only (Workflow #434 LAB-5B1b): the command lines this thread handed to `install`,
/// in order, which the test that pins them reads (`install::gate_434_lab5b1b_lines`).
#[cfg(test)]
pub(crate) mod installed {
    use std::cell::RefCell;

    thread_local! {
        static LINES: RefCell<Vec<Vec<String>>> = const { RefCell::new(Vec::new()) };
    }

    /// One more command line handed to `install`.
    pub(crate) fn record(words: &[String]) {
        LINES.with_borrow_mut(|lines| lines.push(words.to_vec()));
    }

    /// The command lines handed on since the last call.
    pub(crate) fn take() -> Vec<Vec<String>> {
        LINES.take()
    }
}

// Test-only: Workflow #434 LAB-5A, the rescue rows hand their declared parameters on as their
// further flags went before.
#[cfg(test)]
#[path = "gate_434_lab5a.rs"]
mod gate_434_lab5a;
