// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl install` (Workflow #421; `contracts/install-cli.md`): the command-line installer of
//! a single-location root. INST-1 carries `release verify` and `release stage` (a verified build
//! kept under `install\builds\<commit>`), `adopt` (a root that scripts installed taken over with
//! its live build kept), `update plan|apply` and `rollback plan|apply` (the program files
//! replaced in place by those of a kept build under the writer lock, a rollback behind its
//! gate), `undo`, `resume`, `status` and `leftovers`. Like `watchdog` and `start`
//! the family takes `--root`, not `--state-root`, and exists in the CLI only: configuration file
//! edits and daemon restarts belong to the person, so no MCP tool drives it.
//!
//! Every exit prints one result line through `crate::cli_line`: `{…result, "outcome": …}`, the
//! process exiting by the top outcome's category. The outcome is one of the family's folded codes
//! (ruling 54): `install_command_done`, `install_caveat_noted` or `install_command_refused`, its
//! `operation` the command; a step that fails after a change on disk is
//! `install_operation_interrupted`. Replaced and abandoned files are renamed aside and kept; only
//! the `prune` step that ends an update that succeeded (#503 INST-KEEP, `keep`) removes the
//! oldest kept builds and renamed program files beyond their limits.
//!
//! Workflow #434 LAB-3 (`contracts/lab-two-entries.md` §5 to §7): this module moved from
//! `apps/actingctl` unchanged. The Lab's rescue module runs the same commands with
//! [`Face::Rescue`] (`crate::rescue`). Workflow #434 LAB-7: `actingctl install`, which answered
//! with the `install-cli` revision-1 face ([`Face::Install`]), is deleted with its `dispatch`; that
//! face stays for an operation whose journal records no initiator.

// Workflow #434 LAB-3: the modules are the crate's, so that the rescue module (`crate::rescue`)
// runs their commands and steps; nothing outside the crate reads them.
pub(crate) mod adopt;
// Workflow #434 LAB-3: the rescue module's `config replace` and `config restore`.
pub(crate) mod config_swap;
// Workflow #421 INST-2: the stop, the start, the hold's release and the composite update.
pub(crate) mod deploy;
// External runners E2: the rescue module's `external-runner` and `external-runner check`.
pub(crate) mod external_runner;
// External runners E3: the rescue module's `external-runner add`, `remove` and `update`: the
// declaration's reading, the configuration they compose, and how a running Runtime takes it.
pub(crate) mod files;
pub(crate) mod guards;
pub(crate) mod hold;
pub(crate) mod host;
pub(crate) mod runner_change;
pub(crate) mod runner_declaration;
pub(crate) mod runner_edit;
// External runners L2: which program is in a folder, by the declarations there are, and the version of
// the one that is there.
pub(crate) mod runner_inspect;
pub(crate) mod runner_version;
// External runners L3: the hosts of external runners placed in the root, each version in a folder of
// its own: the rescue module's `external-runner host place` and `external-runner host list`.
pub(crate) mod runner_host;
// Workflow #421 INST-5 (first slice): the rescue module's `instance add`, its candidate.
pub(crate) mod instance_add;
pub(crate) mod instance_binding;
pub(crate) mod instance_hot;
// Workflow #513 B1-2: the rescue module's `instance add` applied by a running Runtime, without a
// restart: its dry run, its step `apply_change` and the undo's refusal after it (Workflow #513
// B1-3b: and its `instance remove`'s).
pub(crate) mod instance_change;
// Workflow #479 INST-H: the rescue module's `instance device`, its candidate.
pub(crate) mod instance_device;
// Workflow #513 B1-3b: the rescue module's `instance remove`, its candidate.
pub(crate) mod instance_remove;
pub(crate) mod journal;
// #503 INST-KEEP: the `prune` step that ends an update that succeeded.
pub(crate) mod keep;
pub(crate) mod launch;
pub(crate) mod lock;
pub(crate) mod manifest;
// Workflow #453 S4: the rescue module's `new`, a fresh root with its first configuration.
pub(crate) mod new;
// Workflow #434 LAB-5G5b: the rescue module's `mcp config`, the second generation's snippet.
pub(crate) mod mcp_config;
// Workflow #421 MCP-ENTRY, Workflow #434 LAB-5G5b: the rescue module's `mcp plan` and `mcp
// entries` (LAB-7 deleted the first generation's `mcp-entry plan|list`).
pub(crate) mod mcp_entry;
// Workflow #434 LAB-3: the rescue module's `place`.
pub(crate) mod place;
pub(crate) mod plan;
pub(crate) mod postcheck;
pub(crate) mod programs;
// Since 0.12.205: the way on from an operation that stopped while the configuration or a build
// manifest was not at its path, and what `op status` says of an unfinished operation.
pub(crate) mod recover;
pub(crate) mod release;
// Workflow #429 RB-1: the plan's check that the target names every subsystem the schedules a start
// of it would read require.
pub(crate) mod requires;
pub(crate) mod runtime;
pub(crate) mod state;
// #503 INST-DISK: the state disk held to the soft line before an operation that stops the Runtime
// and starts it again.
pub(crate) mod state_disk;
pub(crate) mod status;
pub(crate) mod undo;
pub(crate) mod update;
// Workflow #453 S9: the rescue module's `vision place`.
pub(crate) mod vision;

// Test-only: Workflow #421 INST-1, test rows IT-1 to IT-4 (frozen model INST-M §12), and the
// neutral release fixture they share.
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod gate_inst1_release;
// Test-only: Workflow #421 INST-1, test rows IT-5 to IT-12, IT-15 and IT-16.
#[cfg(test)]
mod gate_inst1_update;
// Test-only: Workflow #421 INST-2, test rows D-1 to D-9 (#421 deploy design §8 S2).
#[cfg(test)]
mod gate_inst2_deploy;
// Test-only: #411 P49, `mcp-entry list` judges an entry by its pid and its process creation time
// (MCP-ENTRY review L4).
#[cfg(test)]
mod gate_411_p49;
// Test-only: Workflow #429 A.4 a (R-15a), the edges of the UI that runs after an operation.
#[cfg(test)]
mod gate_r15a_ui_edges;
// Test-only: Workflow #429 R-0b, this build's `runtime-client` floor against consoles at 2, 3, 4.
#[cfg(test)]
mod gate_429_r0b_pairing;
// Test-only: Workflow #429 R-15b, the release reader's UI side (A.4 b). Its registry test of the
// contract's codes and words left with the A/B layout (Workflow #429 AB-1, 0.12.78).
#[cfg(test)]
mod gate_r15b_release;
// Test-only: Workflow #434 LAB-3, the register's named tests of the rescue module and the
// unchanged `actingctl install` face.
#[cfg(test)]
mod gate_434_lab3;
// Test-only: Workflow #421 INST-5, the register's named tests of the rescue module's
// `instance add`.
#[cfg(test)]
mod gate_421_inst5;
// Test-only: Workflow #453 S3, the rescue module's `instance add` while the Runtime is stopped,
// `config replace` under the same stopped rule, a hand-back the Runtime answers by holding the
// instance again, and the start after a cold add.
#[cfg(test)]
mod gate_453_s3;
// Test-only: Workflow #479 INST-H, the rescue module's `instance add --handset ios` and `instance
// device` with the private binding file put in place beside the configuration.
#[cfg(test)]
mod gate_479_inst_h;
// Test-only: Workflow #453 P3, the startup and recognition packages `instance add` without `--like`
// takes from the game's bundle: the asked server's own, and what the answer says of one undeclared.
#[cfg(test)]
mod gate_453_p3;
// Test-only: Workflow #434 LAB-5G6, the register's named test of a running MCP server under a
// deploy.
#[cfg(test)]
mod gate_434_lab5g6;

// Test-only: Workflow #434 LAB-5G5b, the register's named tests of the rescue module's MCP rows
// (`mcp plan` against its checked-in sample, `mcp entries`, `mcp config`).
#[cfg(test)]
mod gate_434_lab5g5b;

// Test-only: Workflow #434 LAB-5B1b, the command lines the rescue module's handed rows build,
// pinned before the slice's refactor.
#[cfg(test)]
mod gate_434_lab5b1b_lines;
// Test-only: Workflow #434 LAB-5B1b, the rescue rows' constants held to their rows.
#[cfg(test)]
mod gate_434_lab5b1b;
// Test-only: Workflow #434 LAB-5B1c, the handed rows' flags held to their receivers' lists, and
// `config restore`'s `sha`.
#[cfg(test)]
mod gate_434_lab5b1c;
// Test-only: Workflow #434 LAB-6S0, the detached run of `deploy` and `rollback` carries `Lab-MCP`
// (the marker beside the initiator's variable), as the Lab's MCP server starts it.
#[cfg(test)]
mod gate_434_lab6s0;
// Test-only: Workflow #444 NOTICES-2, the rescue module's `place` of a bundle's notices
// directory.
#[cfg(test)]
mod gate_444_notices2;
// Test-only: Workflow #451 LOAD-P, the rescue module's `place` of a bundle's loading templates
// directory.
#[cfg(test)]
mod gate_451_loadp;
// Test-only: Workflow #455 G-R1, the rescue module's `place` of a bundle's root file `goals.json`
// and the `package` revision a bundle that carries it declares (12; 14 since Workflow #463 V1 fix
// round 3, the revision of version 2).
#[cfg(test)]
mod gate_455_gr1;
// Test-only: Workflow #455 RR1, the rescue module's `place` of a bundle's root file
// `goal-tables.json` and the `package` revision 28 a bundle that carries it declares.
#[cfg(test)]
mod gate_455_rr1;
// Test-only: Realtime S1, the rescue module's `place` of a bundle's root file `realtime.json` and
// the `package` revision 53 a bundle that carries it declares.
#[cfg(test)]
mod gate_realtime_s1;
// Test-only: Workflow #522 C2a, the rescue module's `place` of a bundle's root file
// `display-calibration.json` and the `package` revision 56 a bundle that carries it declares.
#[cfg(test)]
mod gate_522_c2a;
// Test-only: the owner's direction of 12-25, the rescue module's `place` of a bundle whose
// `interrupts.json` writes the member `unknown_screen`, and the `package` revision 57 it declares.
#[cfg(test)]
mod gate_unknown_screen_s1;
// Test-only: Workflow #477 PC-1, the rescue module's `place` of a bundle's root file
// `pack-catalog.json`, of one wrong in its business part, and of a game root that still holds
// `ui.json`.
#[cfg(test)]
mod gate_477_pc1;
// Test-only: #503 SPC-1, the rescue module's `place` refuses in its plan a bundle whose rule,
// held or not, names an outcome key its pack does not declare.
#[cfg(test)]
mod gate_503_spc1;
// Test-only: Workflow #482 K1-C, the rescue module's `place` refuses in its plan a bundle whose
// rule's `feedback_stop` names a key its pack's mapping declares uncertain.
#[cfg(test)]
mod gate_482_k1c;
// Test-only: Workflow #463 V1, the `package` revision 14 a bundle whose packages declare variables
// (and, fix round 3, one that carries `goals.json` version 2) declares, at the installer's edge,
// and this build's declaration of it.
#[cfg(test)]
mod gate_463_v1;
// Test-only: Workflow #451 PLACE-PKG, the rescue module's `place` reads a bundle's declaration by
// the bundle's own rule.
#[cfg(test)]
mod gate_451_place_pkg;
// Test-only: Workflow #434 LAB-6S2-B1, the rescue module's own client binds `lab` with its word and
// keeps the CLI's envelope.
#[cfg(test)]
mod gate_434_lab6s2b1;
// Test-only: #480 PG-2c, every pause of the rescue module's hold is a tool's hold, `quiet_or_lift`.
#[cfg(test)]
mod gate_480_pg2c;
// Test-only: #480 PG-2d, an instance's addition whose added instance's pause stands names no pause
// by hand (PG-2c's leftover test).
#[cfg(test)]
mod gate_480_pg2d;
// Test-only: PAUSE-EXPIRY fix rounds 1 and 2, which of the holds borrows a pause with a deadline
// (`down`, a deploy of a build that reads deadlines, an instance add) and which is refused by one
// (the pause step, a deploy of an older build, a placement, an instance remove).
#[cfg(test)]
mod gate_pause_expiry;
// Test-only: #480 PG-2e, `runtime-client` `min` 12 ([12, 13] with revision 13): the update from
// 0.12.74 and the way back to 0.12.74 and 0.12.73 pass, a build whose tools end at 11 is refused
// (register §1.485). FGBG-1: `min` 18 ([18, 25]), the update from the build before and the way
// back to it pass.
#[cfg(test)]
mod gate_480_pg2e;
// Test-only: Workflow #453 S5 and S6, the rescue module's `place` with no instance bound to the
// bundle's game, and while the Runtime is stopped.
#[cfg(test)]
mod gate_453_cold_place;
// Test-only: Workflow #453 S10, the rescue row `emulators` on the fake host's actingd.
#[cfg(test)]
mod gate_453_s10;
// Test-only: Workflow #453 S7, the rescue rows `vision manifest` and `vision check` on the fake
// host's actingd and Tools.
#[cfg(test)]
mod gate_453_s7;
// Test-only: Workflow #453 S12, the rescue row `state-root claim` and the member `state_root` of
// `op status`, on the fake host's actingd.
#[cfg(test)]
mod gate_453_s12;
// Test-only: #285 S2, what the rescue row `unlock` answers when actingd's `unlock-owner` outlasts
// its wait, gives no report or fails after the release, on the fake host's actingd.
#[cfg(test)]
mod gate_285_s2;
// Test-only: Workflow #454, a post-start check that fails closes its step with what it read.
#[cfg(test)]
mod gate_454_postcheck;
// Test-only: Workflow #453 S4, the rescue row `new` on the release fixture and temporary roots.
#[cfg(test)]
mod gate_453_s4;
// Test-only: MCP-OPTIONAL, a root built or adopted without the two MCP programs, and every later
// check, update, rollback and undo of it.
#[cfg(test)]
mod gate_mcp_optional;
// Test-only: Workflow #453 S9, the rescue row `vision place` on the fake host's actingd.
#[cfg(test)]
mod gate_453_s9;
// Test-only: since 0.12.205, `vision place --provider` on a root whose configuration has no `vision`
// section: the files and the section in one operation, all of it or none.
#[cfg(test)]
mod gate_453_p2;
// Test-only: Workflow #463 S3-1, the packages the plan of `place` says enter or leave scheduling.
#[cfg(test)]
mod gate_463_s31;
// Test-only: Workflow #463 S3-2, the authorization a placement names and the packages it enables.
#[cfg(test)]
mod gate_463_s32;
// Test-only: Workflow #463 S3-18, the packages the undo of a placement makes enter or leave
// scheduling.
#[cfg(test)]
mod gate_463_s318;
// Test-only: Workflow #453 S5b, the composition check after a placement expects the rules digest
// the placed root composes.
#[cfg(test)]
mod gate_453_s5b;
// Test-only: C3 (the coordinator's ruling of 12-08 on the Lab's gaps), the release of a placement's
// own hold waits for a busy instance and, past its wait, leaves the release owed for `op resume`.
#[cfg(test)]
mod gate_place_unpause;
// Test-only: Workflow #429 RB-1, the plan refuses a target that does not name a subsystem the
// schedules a start of it would read require.
#[cfg(test)]
mod gate_429_rb1;
// Test-only: Workflow #503 SD-1, the close step asks again after a settling answer, within its
// wait, and fails at once on any other refusal.
#[cfg(test)]
mod gate_503_sd1;
// Test-only: Workflow #513 B1-2, the rescue module's `instance add` applied by a running Runtime
// without a restart, its way back to the restart, `op resume` and `undo`.
#[cfg(test)]
mod gate_513_b1_2;
// Test-only: Workflow #513 B1-H2, the rescue module's `instance add --handset android` applied by a
// running Runtime with its binding file swapped in first, its ways back, `op resume` and `undo`.
#[cfg(test)]
mod gate_513_b1_h2;
// Test-only: Workflow #513 B1-3b, the rescue module's `instance remove` applied by a running Runtime
// without a restart: its refusals, its hold of one instance, `op resume` and `undo`.
#[cfg(test)]
mod gate_513_b1_3b;
// Test-only: Workflow #513 B1-4, the rescue module's `config replace` of a file that changes one
// instance's entry applied by a running Runtime without a restart, its way back to the restart, `op
// resume` and `undo`.
#[cfg(test)]
mod gate_513_b1_4;
// Test-only: Workflow #513 hot slice 1, what the three changes applied without a restart left open: a
// file put back by hand, an instruction dropped, and the live file looked at again before a swap.
#[cfg(test)]
mod gate_513_hot1;
// Test-only: Workflow #513 hot slice 5, the applications of one phone added and removed while the
// Runtime runs: the id and the group of one that joins, the binding row of one that leaves, and what a
// phone that is not free now answers.
#[cfg(test)]
mod gate_513_hot5;
// Test-only: Workflow #513, since 0.12.201, the rescue module's `instance device` applied by a running
// Runtime without a restart: the pause set before a file is moved and never ended, the order of the two
// files, every stop's `op resume` and `undo`, and the restart where the Runtime does not take it.
#[cfg(test)]
mod gate_513_swap;
// Test-only: Workflow #437 AG-2, the rescue module's `instance add` and `instance device` of an
// Android handset in a device group: the first member without a restart, every other on the
// restart path, `op resume` and `undo` between its two swaps.
#[cfg(test)]
mod gate_437_ag2;
// Test-only: #503 INST-DISK, every operation that stops the Runtime and starts it again, and the
// plan of such an update or rollback, refuses a state disk below the soft line before anything.
#[cfg(test)]
mod gate_503_inst_disk;
// Test-only: #503 INST-KEEP, the `prune` step that ends an update that succeeded: the kept builds
// and the renamed program files beyond their limits, and nothing else.
#[cfg(test)]
mod gate_503_inst_keep;
// Test-only: DEPLOY-READ (the coordinator's ruling of 12-20), the end of an update or rollback
// counts the files its `verify_tree` journalled, and `install status` reads the live manifests
// alone: no tree hashed again for either.
#[cfg(test)]
mod gate_deploy_read;
// Test-only: the coordinator's ruling of 12-08 on the Lab's gaps, second slice: `place --check`
// (C2) and the plan's judgement of the variables of the packs (D2).
#[cfg(test)]
mod gate_place_check;
// Test-only: INSTALL-BUSY, a release of a hold asks every instance and names each one it could not
// hand back by its own code; a running short-lived helper is renamed aside, never refused.
#[cfg(test)]
mod gate_install_busy;
// Test-only: LAB-DECOUPLE fix 1, a Lab command's short-lived actingd child refuses a deploy before
// anything is paused, and one that starts later never leaves the Runtime down.
#[cfg(test)]
mod gate_lab_decouple;
// Test-only: FACT-PREFIX, the configuration facts read by the keys the installer reads when the
// root's Runtime declares `runtime-client` 27, so that a stop passes a store over one frame.
#[cfg(test)]
mod gate_fact_prefix;
// Test-only: Workflow #515 START-ROLLBACK, a `config_replace` with a hold whose new file does not
// start returns to the file it replaced by itself, and `release-hold` after an undo hands back the
// hold's global pause and each instance pause.
#[cfg(test)]
mod gate_515_start_rollback;
// Test-only: Workflow #515 CONFIG-PREFLIGHT, `config replace` and `config restore` hand the running
// Runtime's instructions to check-config in their hold, and a configuration a start could not
// record over them is refused before the close, its hold handed back.
#[cfg(test)]
mod gate_515_preflight;
// Test-only: Workflow #515 CATALOG-PREFLIGHT, a file whose composition check-config reports refused
// as a whole is refused before the hold of a running Runtime, and the post-start check `pauses` does
// not expect the pause of an instance the file removed.
#[cfg(test)]
mod gate_515_catalog_preflight;
// Test-only: External runners E2, the rescue rows `external-runner` and `external-runner check` on
// a temporary root and the fake host's Runtime.
#[cfg(test)]
mod gate_external_e2;
// Test-only: External runners E3, the rescue rows `external-runner add`, `remove` and `update` on a
// temporary root and the fake host's Runtime.
#[cfg(test)]
mod gate_external_e3;
// Test-only: External runners L1, the application and the program's folder those rows and the list
// take, write and say, and `instance remove` of an application a runner is attached to.
#[cfg(test)]
mod gate_external_l1;
// Test-only: External runners L2, the second version of a declaration, an `add` from the program's
// folder alone and the rescue row `external-runner inspect`.
#[cfg(test)]
mod gate_external_l2;
// Test-only: External runners L3, a host placed in the root from an attachment, what of one is
// refused, a placement that stopped, and which host an `add` and an `inspect` take.
#[cfg(test)]
mod gate_external_l3;
// Test-only: the adb gate, S0, the guard `adb` on the adb server of the configuration's port, and
// what the check's adb is started with.
#[cfg(test)]
mod gate_adb_port;
// Test-only: since 0.12.200, a root that holds an A/B selection is refused by the commands that read
// and by the start of `restart`.
#[cfg(test)]
mod gate_retire_ab_slots;
// Test-only: since 0.12.200, an instance a start left without an emulator: the check after the start
// fails for one the command left so or did not mend, and every answer names it.
#[cfg(test)]
mod gate_unresolved_emulator;
// Test-only: since 0.12.205, an update, a configuration's replacement, an undo and an automatic
// rollback stopped before and after every rename of the configuration and the build manifests: the
// root found from the program's place, the status, `op resume` and `undo`.
#[cfg(test)]
mod gate_453_midway;

pub(crate) use host::Host;
// Workflow #421 INST-1, watchdog row 7a″: what the watchdog and `actingctl start` read.
pub(crate) use state::unfinished_operation;

use crate::cli_line::{self, Exit};
use crate::codes::{
    ActingctlCode, ArgumentProblem, InstallCaveat, InstallLocation, InstallRefusal,
};
use actingcommand_contract::outcome::{Category, CauseRelation, Detail, Outcome};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_watchdog::install_state::owes_only_its_end;
use journal::Operation;
use plan::PlanKind;
use serde::Serialize;
use serde_json::{Map, Value, json};
use state::{CurrentState, OperationKind, Paths};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Workflow #434 LAB-3: which face a command answers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// `actingctl install`: the `install-cli` revision-1 face, unchanged until LAB-7 deletes it
    /// (contracts/lab-two-entries.md §5, §11).
    Install,
    /// The Lab's rescue module (§4.3, §5, §6): every journal records the initiator; a one-way
    /// ledger edge needs no acknowledgment and is journalled `one_way`; every pause found on an
    /// instance is a known pause, kept and listed; a guard that fails or is not evaluated is
    /// noted (`install_caveat_noted`, `guard_failed`) and never refuses; a start waits for memory
    /// as long as `install.start.memory_wait_ms` and then goes on.
    Rescue(Initiator),
}

impl Face {
    /// The initiator a journal records: the rescue module's word, none for `actingctl install`.
    pub(crate) const fn initiator(self) -> Option<Initiator> {
        match self {
            Self::Install => None,
            Self::Rescue(initiator) => Some(initiator),
        }
    }

    /// Whether the guards report and never refuse, and the confirmations are gone.
    pub(crate) const fn rescue(self) -> bool {
        matches!(self, Self::Rescue(_))
    }

    /// The face of an operation, by its journal: one the rescue module began records its
    /// initiator, so a resumed or undone operation keeps the rules it began with.
    pub(crate) fn of(journal: &journal::Journal) -> Self {
        journal.initiator.map_or(Self::Install, Self::Rescue)
    }
}

/// The usage of the commands, as the rescue module's rows that run them name them (Workflow #434
/// LAB-7: each run by the root's own `tools\actinglab.exe`, where `actingctl install` ran them).
const USAGE: &str = "usage: actinglab release verify <dir> [--facts <release-facts.json>] [--expect-tag <tag>] [--expect-commit <hex8+>]\nusage: actinglab release stage <dir> [--facts <release-facts.json>] [--expect-tag <tag>] [--expect-commit <hex8+>] [--local-build]\nusage: actinglab adopt [--mcp true|false]\nusage: actinglab deploy <tag-or-commit> [--dir <dir>] [--plan] [--detach]\nusage: actinglab rollback [--to <tag-or-commit>] [--plan] [--detach]\nusage: actinglab op resume <op>\nusage: actinglab undo <op>\nusage: actinglab op status [<op>] [--check-rollback]\nusage: actinglab leftovers\nusage: actinglab down [--reason <reason>]\nusage: actinglab up\nusage: actinglab release-hold <reason>\nusage: actinglab guards --for stop|start";

// Workflow #434 LAB-7: `actingctl install` (its `dispatch`) and `mcp-entry plan|list`, the first
// generation's commands, left with actingctl; `mcp_entry` serves the rescue module's `mcp plan`
// and `mcp entries`.

/// One command's answer: the result members and the top outcome.
#[derive(Debug, Clone)]
pub(crate) struct Answer {
    pub(crate) members: Map<String, Value>,
    pub(crate) outcome: Outcome,
    /// Developer text for the stderr line (the usage).
    pub(crate) text: Option<&'static str>,
}

impl Answer {
    pub(crate) fn new(outcome: Outcome) -> Self {
        Self {
            members: Map::new(),
            outcome,
            text: None,
        }
    }

    /// The answer with one more result member.
    pub(crate) fn with(mut self, member: &str, value: impl Serialize) -> Result<Self, Outcome> {
        debug_assert!(
            member != "outcome",
            "a result member may not be named outcome"
        );
        let value = serde_json::to_value(value).map_err(|error| files::json_failure(&error))?;
        self.members.insert(member.to_owned(), value);
        Ok(self)
    }
}

/// The line of `answer`, which the caller prints: `{…result, "outcome"}`, or `{outcome}` with
/// the developer text for a failure without members.
pub(crate) fn print(answer: Answer) -> Exit {
    if answer.members.is_empty() && answer.outcome.category() > Category::Info {
        cli_line::failure(&answer.outcome, answer.text)
    } else {
        cli_line::success(answer.members, &answer.outcome)
    }
}

/// Runs one `install` command (the words after `install`) against `host` with `face` (Workflow
/// #434 LAB-3: the rescue module runs the same commands with [`Face::Rescue`]).
pub(crate) fn execute_as(words: &[&str], host: &dyn Host, face: Face) -> Answer {
    let result = match words {
        ["release", "verify", rest @ ..] => release::verify(rest, host),
        ["release", "stage", rest @ ..] => release::stage(rest, host, face),
        ["adopt", rest @ ..] => adopt::adopt(rest, host, face),
        ["update", "plan", rest @ ..] => update::plan_command(rest, host, PlanKind::Update, face),
        ["update", "apply", rest @ ..] => update::apply_command(rest, host, PlanKind::Update, face),
        ["rollback", "plan", rest @ ..] => {
            update::plan_command(rest, host, PlanKind::Rollback, face)
        }
        ["rollback", "apply", rest @ ..] => {
            update::apply_command(rest, host, PlanKind::Rollback, face)
        }
        ["undo", rest @ ..] => undo::undo(rest, host, face),
        ["resume", rest @ ..] => resume(rest, host),
        ["status", rest @ ..] => status::status(rest, host),
        ["leftovers", rest @ ..] => status::leftovers(rest, host),
        // Workflow #421 INST-2: the formal stop, the installer's start, the release of a hold and
        // the guards report.
        ["stop", rest @ ..] => deploy::stop_command(rest, host, face),
        ["start", rest @ ..] => deploy::start_command(rest, host, face),
        ["release-hold", rest @ ..] => deploy::release_hold_command(rest, host, face),
        ["guards", rest @ ..] => deploy::guards_command(rest, host, face),
        [word, ..] => Err(cli_line::usage_invalid(
            Some(*word),
            ArgumentProblem::Unknown,
        )),
        [] => Err(Outcome::new(ActingctlCode::ActingctlUsageInvalid)),
    };
    match result {
        Ok(answer) => answer,
        Err(outcome) if outcome.is(ActingctlCode::ActingctlUsageInvalid) => usage(outcome),
        Err(outcome) => Answer::new(outcome),
    }
}

fn usage(outcome: Outcome) -> Answer {
    Answer {
        members: Map::new(),
        outcome,
        text: Some(USAGE),
    }
}

/// Workflow #434 LAB-5B1c: the flags one command takes, one constant beside the command, which
/// its parse reads ([`Flags::parse_by`]): those that take the next word, the list flags and the
/// switches. The lists its parse call gave inline before, unchanged; the rescue module's test
/// holds the flags its rows write to them (`gate_434_lab5b1c`).
#[derive(Debug)]
pub(crate) struct FlagLists {
    pub(crate) with_value: &'static [&'static str],
    pub(crate) lists: &'static [&'static str],
    pub(crate) switches: &'static [&'static str],
}

/// The flags of one command: each at most once, but a list flag (Workflow #421 INST-2:
/// `--known-pause`, `--ack-guard`) as often as it is given.
pub(crate) struct Flags<'a> {
    values: BTreeMap<&'static str, &'a str>,
    lists: BTreeMap<&'static str, Vec<&'a str>>,
    switches: BTreeSet<&'static str>,
}

impl<'a> Flags<'a> {
    /// Parses `words`: each of `with_value` takes the next word, each of `switches` none. An
    /// unknown flag, a repeated one and a flag without its value are refused by name.
    pub(crate) fn parse(
        words: &[&'a str],
        with_value: &[&'static str],
        switches: &[&'static str],
    ) -> Result<Self, Outcome> {
        Self::parse_lists(words, with_value, &[], switches)
    }

    /// Workflow #434 LAB-5B1c: [`Self::parse_lists`] by the command's constant `taken`.
    pub(crate) fn parse_by(words: &[&'a str], taken: &FlagLists) -> Result<Self, Outcome> {
        Self::parse_lists(words, taken.with_value, taken.lists, taken.switches)
    }

    /// [`Self::parse`] with list flags: each of `lists` takes the next word, and may be given
    /// again.
    pub(crate) fn parse_lists(
        words: &[&'a str],
        with_value: &[&'static str],
        lists: &[&'static str],
        switches: &[&'static str],
    ) -> Result<Self, Outcome> {
        let mut flags = Self {
            values: BTreeMap::new(),
            lists: BTreeMap::new(),
            switches: BTreeSet::new(),
        };
        let mut index = 0;
        while index < words.len() {
            let word = words[index];
            if let Some(flag) = lists.iter().copied().find(|flag| *flag == word) {
                let value = words.get(index + 1).copied().ok_or_else(|| {
                    cli_line::usage_invalid(Some(word), ArgumentProblem::ValueMissing)
                })?;
                flags.lists.entry(flag).or_default().push(value);
                index += 2;
            } else if let Some(flag) = with_value.iter().copied().find(|flag| *flag == word) {
                let value = words.get(index + 1).copied().ok_or_else(|| {
                    cli_line::usage_invalid(Some(word), ArgumentProblem::ValueMissing)
                })?;
                if flags.values.insert(flag, value).is_some() {
                    return Err(cli_line::usage_invalid(
                        Some(word),
                        ArgumentProblem::Repeated,
                    ));
                }
                index += 2;
            } else if let Some(flag) = switches.iter().copied().find(|flag| *flag == word) {
                if !flags.switches.insert(flag) {
                    return Err(cli_line::usage_invalid(
                        Some(word),
                        ArgumentProblem::Repeated,
                    ));
                }
                index += 1;
            } else {
                return Err(cli_line::usage_invalid(
                    Some(word),
                    ArgumentProblem::Unknown,
                ));
            }
        }
        Ok(flags)
    }

    pub(crate) fn value(&self, flag: &'static str) -> Option<&'a str> {
        self.values.get(flag).copied()
    }

    /// A flag's value; `actingctl_usage_invalid` (`required`) when it was not given.
    pub(crate) fn required(&self, flag: &'static str) -> Result<&'a str, Outcome> {
        self.value(flag)
            .ok_or_else(|| cli_line::usage_invalid(Some(flag), ArgumentProblem::Required))
    }

    pub(crate) fn switch(&self, flag: &'static str) -> bool {
        self.switches.contains(flag)
    }

    /// Every value of the list flag `flag`, in the order given.
    pub(crate) fn list(&self, flag: &'static str) -> Vec<&'a str> {
        self.lists.get(flag).cloned().unwrap_or_default()
    }
}

/// `actingctl_usage_invalid` for a flag whose value names something that cannot be used.
pub(crate) fn unusable(flag: &str) -> Outcome {
    cli_line::usage_invalid(Some(flag), ArgumentProblem::Unusable)
}

/// The root `--root` names; one that cannot be resolved is unusable, with the OS's failure.
pub(crate) fn resolve_root(flags: &Flags<'_>) -> Result<Paths, Outcome> {
    let root = flags.required("--root")?;
    Paths::resolve(Path::new(root)).map_err(|cause| unusable("--root").caused_by(cause))
}

/// `install_command_done` of the command `operation`.
pub(crate) fn done(operation: InstallLocation) -> Outcome {
    Outcome::new(ActingctlCode::InstallCommandDone).operation(operation)
}

/// `install_command_refused` of the command `operation`, `refusal` saying why.
pub(crate) fn refusal(operation: InstallLocation, refusal: InstallRefusal) -> Outcome {
    Outcome::new(ActingctlCode::InstallCommandRefused)
        .operation(operation)
        .install_refusal(refusal)
}

/// `install_caveat_noted` of the command `operation`, `caveat` saying what was left unchecked,
/// pending or on the previous build.
pub(crate) fn caveat(operation: InstallLocation, caveat: InstallCaveat) -> Outcome {
    Outcome::new(ActingctlCode::InstallCaveatNoted)
        .operation(operation)
        .install_caveat(caveat)
}

/// `install_command_refused` (`layout_ab_unsupported`) for a root that holds acsetup's A/B
/// selection.
pub(crate) fn refuse_ab(operation: InstallLocation, paths: &Paths) -> Result<(), Outcome> {
    let selection = paths.selection();
    if selection.exists() {
        return Err(refusal(operation, InstallRefusal::LayoutAbUnsupported).path(selection));
    }
    Ok(())
}

/// The flags `install resume` takes (Workflow #434 LAB-5B1c; the rescue module's `op resume`).
pub(crate) static RESUME_FLAGS: FlagLists = FlagLists {
    with_value: &["--root", "--operation"],
    lists: &[],
    switches: &[],
};

/// `install resume --root <root> --operation <id>`: continues the unfinished operation from its
/// journal; each step's postcondition is checked on disk first. An operation whose end (or its
/// undo's) is in its journal while `current.json` still names it (a crash before the rename,
/// review S1 F5) only has `current.json` retired and answers the end it recorded (Workflow #463
/// S3-18 fix round 1: of the undo of a `pack_place` operation, with the `schedule_changes` its
/// undo record holds and their warnings).
fn resume(words: &[&str], host: &dyn Host) -> Result<Answer, Outcome> {
    let flags = Flags::parse_by(words, &RESUME_FLAGS)?;
    let paths = resolve_root(&flags)?;
    let operation_id = flags.required("--operation")?;
    match state::read_current(&paths) {
        CurrentState::Unfinished(current) if current.operation_id == operation_id => {}
        CurrentState::Unfinished(_) | CurrentState::Unreadable(_) => {
            journal::refuse_unfinished(InstallLocation::Resume, &paths)?;
            return Err(unusable("--operation"));
        }
        CurrentState::None => return Err(unusable("--operation")),
    }
    let operation = Operation::load(host, &paths, operation_id, InstallLocation::Resume)?;
    // Since 0.12.205: a file that stays in its place, away since the stop, is put back first.
    recover::settle(&operation, InstallLocation::Resume)?;
    if instance_binding::is_binding(operation.journal()) {
        return instance_binding::recover(operation, None)
            .map(|answer| resumed(operation_id, answer));
    }
    if instance_hot::guarded(operation.journal()) {
        return instance_hot::recover(operation, None).map(|answer| resumed(operation_id, answer));
    }
    if operation.ended() {
        // Workflow #463 S3-18 fix round 1: an undo of a placement that ended its steps answers
        // the lists its record holds and their warnings, as the undo itself answered them.
        let scheduling = if operation.journal().kind == OperationKind::PackPlace
            && operation.journal().undo.is_some()
        {
            place::undone(&operation)
        } else {
            None
        };
        let ended = operation.retire_ended()?;
        let answer = match &scheduling {
            Some(undone) => Answer::new(plan::with_notes(ended, &undone.notes()))
                .with("schedule_changes", undone.value())?,
            None => Answer::new(ended),
        };
        return Ok(resumed(operation_id, answer));
    }
    if operation.journal().finished() || operation.journal().undo.is_some() {
        return Err(unusable("--operation"));
    }
    let answer = match operation.journal().kind {
        OperationKind::ReleaseStage => release::resume(operation)?,
        OperationKind::Adopt => adopt::resume(operation)?,
        OperationKind::Update
        | OperationKind::Rollback
        | OperationKind::Stop
        | OperationKind::Start
        | OperationKind::ReleaseHold
        | OperationKind::ConfigReplace
        | OperationKind::PackPlace
        | OperationKind::VisionPlace => update::resume(operation)?,
        // Workflow #453 S4: the rescue module's `new`.
        OperationKind::New => new::resume(operation)?,
        // External runners L3: the rescue module's `external-runner host place`.
        OperationKind::RunnerHostPlace => runner_host::resume(operation)?,
    };
    Ok(resumed(operation_id, answer))
}

/// Since 0.12.205 (`contracts/install-cli.md`, "Settling a change whose Runtime is gone"): what the
/// start `command` does first with an unfinished conditional binding or hot-only change whose success
/// is recorded: ends it as `op resume` does, which sends nothing and moves no file, and answers what it
/// ended (`operation_id`, `applied`, `settled_by`, `outcome`; `applied` is null of one another change
/// overtook). Only with no Runtime running, as the start itself. `None` for every other root: whatever
/// else is unfinished stays for [`journal::refuse_unfinished`], and one that could not be ended is its
/// refusal with what stood in the way.
pub(crate) fn settle_answered(
    host: &dyn Host,
    paths: &Paths,
    command: InstallLocation,
) -> Result<Option<Value>, Outcome> {
    let Some(Some(operation_id)) = unfinished_operation(&paths.root) else {
        return Ok(None);
    };
    if !owes_only_its_end(&paths.root, &operation_id) {
        return Ok(None);
    }
    let loaded = plan::load(paths, command)?;
    launch::refuse_running(host, paths, &loaded.state_root, command)?;
    let operation = Operation::load(host, paths, &operation_id, InstallLocation::Resume)?;
    let answer = if instance_binding::is_binding(operation.journal()) {
        instance_binding::recover(operation, None)?
    } else {
        instance_hot::recover(operation, None)?
    };
    journal::refuse_unfinished(command, paths)
        .map_err(|refusal| refusal.joined(CauseRelation::CausedBy, answer.outcome.clone()))?;
    let member = |name: &str| answer.members.get(name).cloned().unwrap_or(Value::Null);
    Ok(Some(json!({
        "operation_id": operation_id,
        "applied": member("applied"),
        "settled_by": member(instance_binding::SettledBy::MEMBER),
        "outcome": answer.outcome.envelope(Detail::Codes),
    })))
}

/// `install_command_done` of `install resume` over the resumed operation's own answer: its
/// members, and its outcome (the operation's own done) as the `related` link. An operation that
/// ended refused answers its refusal.
fn resumed(operation_id: &str, answer: Answer) -> Answer {
    if answer.outcome.category() > Category::Info {
        return answer;
    }
    let outcome = done(InstallLocation::Resume)
        .install_operation_id(operation_id)
        .link(CauseRelation::Related, answer.outcome);
    Answer {
        members: answer.members,
        outcome,
        text: None,
    }
}
