// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #373 NAV-T (M-373 v1.1 §3.9 second row, §10.1 NAV-4; wave-18 ruling 1):
//! `actinglab standard-pack check --root <game root>` runs, on an installed game root
//! `<standard_packs.root>/<game>/`, the checks `package bundle` runs on the root it lays out,
//! and lists the packs whose entry pages the page list does not hold. It only reads. ROUT-L
//! RL-1a: it checks the root's `schedule.json` too, by the Runtime's composer. Workflow #392
//! DA-4: and its `display-layout.json`, by the Runtime's root reader.
//!
//! ROUT-L RL-1a (contracts/standard-pack-schedule.md): `actinglab standard-pack compose --root
//! <standard_packs.root> --instance <alias>=<game>/<server>... --out <new directory>` composes
//! the schedule rules of the bound games as the Runtime composes them and writes the four V2
//! documents and the manifest. It writes a new directory, so `--dry-run` refuses it.
//!
//! Workflow #464 P1 (contracts/standard-pack-authoring.md; register §1.377): `actinglab
//! standard-pack adopt --repo <checkout> (--record-id <id> | --package <path>) [--decide
//! <decision.json>] [--replace] [--state-dir <dir>]` makes a recorded package a member of its
//! game's standard pack in a resource repository's checkout. Under `--dry-run` it runs every check
//! and writes nothing in the repository. Workflow #463 S3-4: `--held-reason <text>
//! [--held-reference <text>]` in place of `--decide` is the decision of the class `held` without a
//! document, read by the same reader as one. Workflow #463 AD-1: `--session-state-dir <dir>` beside
//! `--record-id` names the directory the recording is read from (the recording commands' session
//! state directory), which adoption only reads, so that the state directory, where it writes, may
//! lie on the checkout's volume.
//!
//! Workflow #464 P2 (contracts/resource-verify.md, "`standard-pack build`"): `actinglab
//! standard-pack build --repo <checkout> --source-repository <owner>/<name> --out <directory>
//! [--commit <40-hex>]` builds a game's whole standard pack from one commit of its working root, on
//! the steps of `resource verify` (`crate::resource_verify`). It writes a directory, so `--dry-run`
//! refuses it.
//!
//! Workflow #464 P3 (contracts/standard-pack-schedule.md, "Readiness"): `actinglab standard-pack
//! ready --root <game root>` answers, for every pack of the root, whether the scheduler can
//! dispatch it or what it waits for, the thirteen items judged by the resource tooling's one
//! function. It reads the game root only: it writes nothing, starts nothing and reads no
//! installation, so the items of an installation are answered not judged (I3 an information
//! line), no pack is answered dispatchable, and the answer says `installation: not_read`.
//!
//! Workflow #463 S3-10 (contracts/standard-pack-trial.md; register §1.417): `actinglab
//! standard-pack trial --instance <x> --package <dir> [--authorization <reference>] [--variable
//! <name>=<json>]... [--expect <outcome_key>] [--root <game root>] [--state-dir <dir>] --plan`
//! answers the plan of one trial run on a real application and every refusal before it (the
//! resource tooling's `plan_standard_pack_trial`). A plan asks for no authorization (fix round 2).
//! Workflow #503 TRIAL (0.12.101): the line has no `--irreversible` (one given is refused as any
//! flag the row does not take), and the run of a package the irreversible mark flags needs its
//! authorization alone.
//!
//! Workflow #463 S3-11 (contracts/standard-pack-trial.md, "The run"; register §1.418): without
//! `--plan` the line sends the trial's one run, after everything the plan does and the refusals only
//! the run needs (the resource tooling's `check_trial_run`), and before anything is written: the
//! request `run start` sends, by its own function (`lab_ops::core_ops::run_start_prepared`), on the
//! Lab channel with this process's initiator, waited for as `run start` waits (to its receipt, or
//! up to `--wait` by `lab_ops::wait::wait_at_most`), then the run read as `run show` reads it
//! (`lab_ops::run_show::read`). The end it reads is answered and recorded once by the resource
//! tooling's writer; an end not read is answered with the run's request id and the line that reads
//! it later, `--collect <request_id>`, which sends nothing. A result that is not known is answered
//! as that; nothing is ever sent again. A passed trial is not an authorization to enable; a trial
//! counts nothing toward a break-in; a trial is one run, sent once. Fix round 2: `--collect` takes
//! only a run sent by hand on the Lab's channel; a run has one record, whatever content the
//! package directory holds when it is collected; a run is answered by its end state. Workflow
//! #463 S3-8, S3-9 fix round 1: a run whose connection ended before any of its receipt came back
//! is answered with `next` `{unconfirmed: no_receipt}`, never the line that reads the end later.
//!
//! Workflow #463 S3-14 (contracts/standard-pack-schedule.md, "Where a pack stands"; register
//! §1.446): `actinglab standard-pack status --root <game root> [--repo <checkout game root>]
//! [--package-id <id>] [--state-dir <dir>]` answers where each pack of the root stands (the
//! resource tooling's `standard_pack_status`): formed, its readiness items and what is missing, the
//! latest trial of its content, and whether the root's schedule enables it. It only reads; the
//! placement journals, which the rescue module reads, are not read here (`journals_not_read`).
//!
//! Workflow #463 S3-15a (contracts/standard-pack-schedule.md, "Where a pack stands"; register
//! §1.451): with `--installation` the line reads the installation actinglab runs from, located as
//! every rescue row locates it (`lab_ops::locate`), and hands the resource tooling's status what
//! it read ([`read_installation`]): first the rescue module's one read of its placement journals
//! (`placements_enabling`), which refuses a `--root` that is not the installation's game root of
//! its game before anything else is read; then one run of the installation's `actingd suspended`,
//! started and bounded as `diagnose` starts it (`SuspensionReport::start` with `diagnose`'s CLI
//! budget, its report read by `SuspensionReport::document`); and, when that report was read, the
//! composed bindings as the Lab's `packs` reads them. A build without the rescue module refuses
//! `--installation` (`package_status_installation_unbuilt`). It writes nothing. Fix round 1
//! (register §1.451, "Fix round 1"): the rescue module checks the root first; the child is started
//! next and runs while the journals and the composed bindings are read; the child's outcome
//! follows `ACTINGCOMMAND_DETAIL`.
//!
//! Workflow #477 PC-1 (contracts/pack-catalog.md, "Who writes it"; register §1.438): `actinglab
//! standard-pack catalog --root <root> [--plan]` builds or brings up to date a game root's
//! `pack-catalog.json` from what the root declares (the resource tooling's
//! `write_standard_pack_catalog`): with `--plan` it writes nothing and answers the document; without
//! it, it writes the file atomically. Under the global `--dry-run` only `--plan` runs. Fix round 1:
//! `--root` is a resource repository's checkout (the game from its `applications.json`, the
//! registry the build's `package_bundle` makes of its `packs/`, the file written at its root) or a
//! built game root (`bundle.json`, its directory named as its game).

use crate::{CliError, CliOutcome, ErrorKind, FlagArgs, GlobalOptions};
use actingcommand_contract::codes::{ContractCode, ContractLocation};
use actingcommand_contract::outcome::{Detail, IoOp, Outcome, RawSource};
use actingcommand_contract::{EventQuery, ProjectionProfile, RequestId};
use actingcommand_lab_ops::cli_line::{self, Exit};
use actingcommand_lab_ops::codes::{ArgumentProblem, RunState};
use actingcommand_lab_ops::core_ops::{parse_duration, run_start_prepared};
use actingcommand_lab_ops::wait::{Waited, wait_at_most};
use actingcommand_lab_ops::{instance_selector, run_evidence, run_show, unresolved_readings, wait};
use actingcommand_resource_tooling::{
    AdoptDecision, AdoptSource, AdoptWorktree, PackTrialRecord, ResourceToolingCode,
    StandardPackAdoptRequest, StandardPackCatalogCutRequest, StandardPackCatalogRequest,
    StandardPackCheckRequest, StandardPackComposeRequest, StandardPackReadyRequest,
    StandardPackStatusRequest, StandardPackTrialAnswer, StandardPackTrialRequest,
    StatusInstallation, TrialCollectProblem, TrialPlan, TrialRecordPlan, TrialRunEnd,
    TrialRunUnconfirmed, check_standard_pack_root, check_trial_run, compose_standard_packs,
    cut_standard_pack_catalog, judge_standard_pack_readiness, plan_standard_pack_trial,
    standard_pack_adopt, standard_pack_status_with, trial_record_of_run,
    write_standard_pack_catalog, write_trial_record,
};
// Workflow #463 AC-1: the Lab's own parts adoption calls: `record ready`'s one function (#463
// S3-17) and the one runner of a regression case; fix round 1: `resource regression`'s one reading
// of a case directory and its one listing of the cases that did not pass.
use crate::resource_verify::regression::{
    CasePackages, CaseRead, CaseRun, NotPassed, case_of_directory, not_passed,
};
use actingcommand_contract::{LabError, LabResult};
use actingcommand_lab::{
    RecordStopOptions, RegressionCaseVerdict, RegressionCheck, RegressionPackage,
    RegressionVerdict, record_ready_by_id,
};
use actingcommand_resource_tooling::{
    AdoptCaseAt, AdoptCaseRun, AdoptCaseVerdict, AdoptCasesRun, AdoptLab, ReadyRefused,
    RecordingReady,
};
use std::collections::BTreeSet;
// Workflow #463 S3-15a: what `standard-pack status --installation` reads, where the rescue module
// is built (Windows), and the refusal of a build without it.
#[cfg(windows)]
use actingcommand_lab_ops::diagnose::{CLI_READ_BUDGET, SuspensionReport};
#[cfg(windows)]
use actingcommand_lab_ops::locate::Location;
#[cfg(windows)]
use actingcommand_lab_ops::packs;
#[cfg(windows)]
use actingcommand_lab_rescue::rescue::{InstalledPlacements, placements_enabling};
#[cfg(not(windows))]
use actingcommand_resource_tooling::status_installation_unbuilt;
#[cfg(windows)]
use actingcommand_resource_tooling::{
    ComposedBindings, InstallationJournals, InstallationPairs, PlacementAuthorization,
    status_root_not_installed,
};
use actingcommand_runtime_client::{
    ContainedRunState, ContainedRunStatus, RunDispatch, RunKey, RunOrigin, RuntimeClient,
    RuntimeClientError,
};
use serde_json::{Map, Value, json};
#[cfg(windows)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

/// Workflow #434 LAB-5B2: the flags `standard-pack check` takes.
pub(crate) const CHECK_FLAGS: [&str; 1] = ["--root"];
/// Workflow #434 LAB-5B2: the flags `standard-pack compose` takes (its own `--instance`, given
/// after the command's words, `cli_parse::COMMAND_OPTIONS`).
pub(crate) const COMPOSE_FLAGS: [&str; 3] = ["--root", "--instance", "--out"];
/// Workflow #464 P1: the flags `standard-pack adopt` takes. Workflow #463 S3-4: and the two of a
/// held decision without a document. Workflow #463 AD-1: and the recordings' own directory.
pub(crate) const ADOPT_FLAGS: [&str; 9] = [
    "--repo",
    "--record-id",
    "--package",
    DECIDE_FLAG,
    HELD_REASON_FLAG,
    HELD_REFERENCE_FLAG,
    "--replace",
    "--state-dir",
    SESSION_STATE_DIR_FLAG,
];
/// Workflow #463 AD-1: the directory the recording `--record-id` names is read from, named after
/// the recording commands' own word for it, their session state directory
/// (`ACTINGLAB_SESSION_STATE_DIR`); without it, the state directory, as before.
const SESSION_STATE_DIR_FLAG: &str = "--session-state-dir";
/// Workflow #463 S3-4: the decision document's flag, and the two of a held decision without one.
const DECIDE_FLAG: &str = "--decide";
const HELD_REASON_FLAG: &str = "--held-reason";
const HELD_REFERENCE_FLAG: &str = "--held-reference";
/// Workflow #464 P1: the flag of `standard-pack adopt` that takes no value, which takes none from
/// the next word but `true` or `false` (`FlagArgs::parse_switches`).
pub(crate) const ADOPT_SWITCHES: [&str; 1] = ["--replace"];
/// Bytes of git's stderr one `raw_text` keeps (the key table's bound).
const RAW_TEXT_LIMIT: usize = 4096;
/// The variables that would point git away from `--repo`.
const REDIRECTING_VARIABLES: [&str; 4] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
];
/// Workflow #464 P3: the flags `standard-pack ready` takes.
pub(crate) const READY_FLAGS: [&str; 1] = ["--root"];
/// Workflow #463 S3-10: the flags `standard-pack trial` takes; its instance is actinglab's global
/// `--instance`, as on every own command that acts on one. Workflow #463 S3-11: and the run's
/// two, `--collect` and `--wait`. Workflow #503 TRIAL: no `--irreversible`.
pub(crate) const TRIAL_FLAGS: [&str; 9] = [
    "--package",
    "--authorization",
    "--variable",
    "--expect",
    "--root",
    "--state-dir",
    "--plan",
    COLLECT_FLAG,
    WAIT_FLAG,
];
/// Workflow #463 S3-11: the run's two flags: the run of an earlier trial whose end is read and
/// recorded, and how long the run is waited for. A plan takes neither.
const COLLECT_FLAG: &str = "--collect";
const WAIT_FLAG: &str = "--wait";
/// Workflow #463 S3-10: the flags of `standard-pack trial` that take no value, which take none
/// from the next word but `true` or `false` (`FlagArgs::parse_switches`). Workflow #503 TRIAL:
/// `--plan` alone.
pub(crate) const TRIAL_SWITCHES: [&str; 1] = ["--plan"];
/// Workflow #463 S3-10: the row's name, which its refusals name.
const TRIAL: &str = "standard-pack trial";
/// Workflow #463 S3-14: the flags `standard-pack status` takes, each once. Workflow #463 S3-15a:
/// and `--installation`.
pub(crate) const STATUS_FLAGS: [&str; 5] = [
    "--root",
    "--repo",
    "--package-id",
    "--state-dir",
    INSTALLATION_FLAG,
];
/// Workflow #463 S3-15a: the switch that reads the installation actinglab runs from.
const INSTALLATION_FLAG: &str = "--installation";
/// Workflow #463 S3-15a: the flag of `standard-pack status` that takes no value, which takes none
/// from the next word but `true` or `false` (`FlagArgs::parse_switches`).
pub(crate) const STATUS_SWITCHES: [&str; 1] = [INSTALLATION_FLAG];
/// Workflow #463 S3-14: the row's name, which its refusals name.
const STATUS: &str = "standard-pack status";
/// Workflow #477 PC-1: the flags `standard-pack catalog` takes, and the one of them that takes no
/// value, which takes none from the next word but `true` or `false` (`FlagArgs::parse_switches`).
/// Workflow #477 PC-2: and `--refresh`, repeatable, and `--displays`. Workflow #477 CV-1: and
/// `--values` and `--schema-version`. Workflow #477 CV-2: and the switch `--cut`.
pub(crate) const CATALOG_FLAGS: [&str; 7] = [
    "--root",
    "--plan",
    REFRESH_FLAG,
    DISPLAYS_FLAG,
    VALUES_FLAG,
    SCHEMA_VERSION_FLAG,
    CUT_FLAG,
];
pub(crate) const CATALOG_SWITCHES: [&str; 2] = ["--plan", CUT_FLAG];
/// Workflow #477 CV-2: the cut-over of the root's `schedule.json` to its version 2
/// `pack-catalog.json`, which takes `--root` and `--plan` alone.
const CUT_FLAG: &str = "--cut";
/// Workflow #477 PC-2: the package whose entry's business part is brought up to date from its
/// rules, once per package; and the display file whose entries replace named entries' displays.
const REFRESH_FLAG: &str = "--refresh";
const DISPLAYS_FLAG: &str = "--displays";
/// Workflow #477 CV-1: the values file whose items replace named parts' value and marks; and the
/// version the line writes, whose one value is [`SCHEMA_VERSION_2`].
const VALUES_FLAG: &str = "--values";
const SCHEMA_VERSION_FLAG: &str = "--schema-version";
const SCHEMA_VERSION_2: &str = "2";

pub(crate) fn options() -> [&'static str; 1] {
    ["--root <installed game root: <standard_packs.root>/<game>>"]
}

/// Workflow #464 P3: the flags of `standard-pack ready`.
pub(crate) fn ready_options() -> [&'static str; 1] {
    ["--root <a game root, installed or a bundle laid out as one: <standard_packs.root>/<game>>"]
}

/// ROUT-L RL-1a: the flags of `standard-pack compose`.
pub(crate) fn compose_options() -> [&'static str; 3] {
    [
        "--root <standard_packs.root: the directory of the game roots>",
        "--instance <alias>=<game>/<server> (repeatable, once per bound instance)",
        "--out <new directory: tasks.json, pools.json, activity.json, timeline.json, manifest.json>",
    ]
}

/// Workflow #464 P1: the flags of `standard-pack adopt`. Workflow #463 AD-1: and
/// `--session-state-dir`.
pub(crate) fn adopt_options() -> [&'static str; 9] {
    [
        "--repo <the game's working root in a resource repository's checkout>",
        "--record-id <a stopped recording of the state directory, or of --session-state-dir>",
        "--package <a content directory, .zip or .json container>",
        "--decide <decision.json: actingcommand.pack-decision.v1; a first adoption needs it or --held-reason>",
        "--held-reason <text> (the decision of the class held without a document: its reason; not with --decide)",
        "--held-reference <text> (with --held-reason only: the held decision's reference)",
        "--replace (adopt a package adopted before again)",
        "--state-dir <the Lab's state directory: the check tree, the kept copies, the trial records; default actinglab's>",
        "--session-state-dir <with --record-id only: the recording commands' session state directory the recording is read from, only read; default the state directory>",
    ]
}

/// Workflow #477 PC-1: the flags of `standard-pack catalog`. Workflow #477 PC-2: `--refresh` and
/// `--displays`. Workflow #477 CV-1: `--values` and `--schema-version`. Workflow #477 CV-2:
/// `--cut`.
pub(crate) fn catalog_options() -> [&'static str; 7] {
    [
        "--root <a resource repository's checkout (applications.json and packs/; the file is written at its root) or a built game root (<game>/ with bundle.json); never inside an installation>",
        "--plan (answers the pack-catalog.json it would write; writes nothing)",
        "--refresh <package_id> (repeatable, once per package: its entry's consumes and produces computed again from its rules, its display and its place kept; answered in refreshed, a package without an entry added; one the registry does not hold or named twice refused standard_pack_catalog_refresh_refused, package_not_listed or package_repeated)",
        "--displays <absolute path of {schema_version: actingcommand.pack-catalog-displays.v1, groups?: [{id, title}], packs: [{package_id, title, summary, group?, risk?}]}> (each named entry's display replaced whole, its business part untouched; a group not in the catalog added, answered in groups_added; one there with another title refused)",
        "--values <absolute path of {schema_version: actingcommand.pack-catalog-values.v1, packs: [{package_id, rule_id?, value?: {milli, origin?}, limited?, realization?}]}> (version 2 only: each named part's value and marks replaced whole, its effects untouched, answered in values_written; refused as a display file is, standard_pack_catalog_display_refused)",
        "--schema-version 2 (writes version 2: the business part in full, a version 1 file converted, each entry's business part its rules', answered in converted; without it a file keeps its version)",
        "--cut (with --root and --plan alone: switches schedule.json to catalog_business, its rules' business members taken off, only when the root composes byte for byte the same with its version 2 catalog; otherwise refused with each difference and nothing written)",
    ]
}

/// Workflow #463 S3-10: the flags of `standard-pack trial`. Workflow #463 S3-11: the run's.
/// Workflow #503 TRIAL: no `--irreversible`.
pub(crate) fn trial_options() -> [&'static str; 10] {
    [
        "--instance <the instance the trial is for; the run is sent to it>",
        "--package <a pack directory: packs/<id> of a checkout or a placed pack; no container>",
        "--authorization <the owner's authorization reference, 1 to 1024 bytes; the run needs it>",
        "--variable <name>=<json> (repeatable; judged by the plan; the run carries it)",
        "--expect <an outcome key the package declares; the run answers whether it matched>",
        "--root <judges the mark; a pack it does not register is marked; without it not judged>",
        "--state-dir <the Lab's state directory, where trial records go; default actinglab's>",
        "--plan (the plan only; nothing is sent or written)",
        "--collect <request_id> (reads that run's end and records it; sends nothing)",
        "--wait <duration> (the longest the run is waited for; absent: until its receipt)",
    ]
}

/// Workflow #463 S3-14: the flags of `standard-pack status`. Workflow #463 S3-15a: and
/// `--installation`.
pub(crate) fn status_options() -> [&'static str; 5] {
    [
        "--root <a game root, installed or a bundle laid out as one: <standard_packs.root>/<game>>",
        "--repo <the game's working root in a checkout: each pack's packs/<id> content beside the root's>",
        "--package-id <one pack of the root: its row alone; the counts stay the root's>",
        "--state-dir <the Lab's state directory, where trial records are read; default actinglab's>",
        "--installation (reads the installation actinglab runs from: its placement journals and one actingd suspended; --root must be its game root)",
    ]
}

pub(crate) fn run_standard_pack(
    sub: &str,
    global: &GlobalOptions,
    args: &[String],
) -> CliOutcome<Value> {
    match sub {
        "check" => {
            let flags = FlagArgs::parse_values(args)?;
            if let Some(flag) = flags
                .flags
                .keys()
                .find(|flag| !CHECK_FLAGS.contains(&flag.as_str()))
            {
                return Err(CliError::usage(format!(
                    "standard-pack check does not accept {flag}"
                )));
            }
            flags.expect_positionals("standard-pack check", 0)?;
            let response = check_standard_pack_root(StandardPackCheckRequest {
                root: flags.required_path("--root")?,
            })?;
            serde_json::to_value(response).map_err(|error| {
                CliError::device(format!("failed to serialize the check result: {error}"))
            })
        }
        "compose" => {
            let flags = FlagArgs::parse_values(args)?;
            if let Some(flag) = flags
                .flags
                .keys()
                .find(|flag| !COMPOSE_FLAGS.contains(&flag.as_str()))
            {
                return Err(CliError::usage(format!(
                    "standard-pack compose does not accept {flag}"
                )));
            }
            flags.expect_positionals("standard-pack compose", 0)?;
            for flag in ["--root", "--out"] {
                if flags.count(flag) > 1 {
                    return Err(CliError::usage(format!(
                        "standard-pack compose takes {flag} once"
                    )));
                }
            }
            let root = flags.required_path("--root")?;
            let out = flags.required_path("--out")?;
            let instances = flags
                .values("--instance")
                .iter()
                .map(|value| binding(value))
                .collect::<CliOutcome<Vec<_>>>()?;
            if instances.is_empty() {
                return Err(CliError::usage(
                    "missing --instance <alias>=<game>/<server>",
                ));
            }
            crate::dry_run_gate::refuse(
                global,
                "standard-pack compose",
                Some("standard-pack check"),
                Value::Null,
            )?;
            let response = compose_standard_packs(StandardPackComposeRequest {
                root,
                instances,
                out,
            })?;
            serde_json::to_value(response).map_err(|error| {
                CliError::device(format!("failed to serialize the composition: {error}"))
            })
        }
        // Workflow #464 P2: a game's whole standard pack from one commit of its working root.
        "build" => crate::resource_verify::run_standard_pack_build(global, args),
        "adopt" => run_adopt(global, args),
        // Workflow #464 P3: the readiness of every pack of a game root; it only reads.
        "ready" => {
            let flags = FlagArgs::parse_values(args)?;
            if let Some(flag) = flags
                .flags
                .keys()
                .find(|flag| !READY_FLAGS.contains(&flag.as_str()))
            {
                return Err(CliError::usage(format!(
                    "standard-pack ready does not accept {flag}"
                )));
            }
            flags.expect_positionals("standard-pack ready", 0)?;
            let response = judge_standard_pack_readiness(&StandardPackReadyRequest {
                root: flags.required_path("--root")?,
                declared_package: None,
                installation: None,
            })?;
            serde_json::to_value(response).map_err(|error| {
                CliError::device(format!("failed to serialize the readiness: {error}"))
            })
        }
        // Workflow #463 S3-10: the plan of a trial on a real application; Workflow #463 S3-11:
        // without `--plan`, its one run.
        "trial" => run_trial(global, args),
        // Workflow #463 S3-14: where each pack of a game root stands; it only reads.
        "status" => run_status(args),
        // Workflow #477 PC-1: the writer of a game root's `pack-catalog.json`.
        "catalog" => run_catalog(global, args),
        other => Err(CliError::usage(format!(
            "unknown standard-pack command: {other}"
        ))),
    }
}

/// Workflow #477 PC-1: `standard-pack catalog` (module doc). A flag off its list, a positional
/// word, `--root` twice or without its value is a usage error before anything is read; under the
/// global `--dry-run` the line without `--plan` is `dry_run_unsupported` (it writes the file), its
/// read-only form `--plan`. Workflow #477 PC-2: `--refresh <package_id>` may be given once per
/// package (the resource tooling refuses a package named twice, by its word), `--displays <file>`
/// once; either without its value is a usage error before anything is read.
fn run_catalog(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_switches(args, &CATALOG_SWITCHES);
    if let Some(flag) = flags
        .flags
        .keys()
        .find(|flag| !CATALOG_FLAGS.contains(&flag.as_str()))
    {
        return Err(CliError::usage(format!(
            "standard-pack catalog does not accept {flag}"
        )));
    }
    flags.expect_positionals("standard-pack catalog", 0)?;
    for flag in CATALOG_FLAGS {
        if flag != REFRESH_FLAG && flags.count(flag) > 1 {
            return Err(CliError::usage(format!(
                "standard-pack catalog takes {flag} once"
            )));
        }
    }
    let root = flags.required_path("--root")?;
    let plan = flags.bool("--plan");
    // Workflow #477 CV-2: the cut-over takes the root and `--plan` alone.
    if flags.bool(CUT_FLAG) {
        if let Some(flag) = [
            REFRESH_FLAG,
            DISPLAYS_FLAG,
            VALUES_FLAG,
            SCHEMA_VERSION_FLAG,
        ]
        .into_iter()
        .find(|flag| flags.given(flag))
        {
            return Err(CliError::usage(format!(
                "standard-pack catalog {CUT_FLAG} takes --root and --plan alone, not {flag}"
            )));
        }
        if !plan {
            crate::dry_run_gate::refuse(
                global,
                "standard-pack catalog --cut",
                Some("standard-pack catalog --cut --plan"),
                Value::Null,
            )?;
        }
        let response = cut_standard_pack_catalog(StandardPackCatalogCutRequest { root, plan })?;
        return serde_json::to_value(response).map_err(|error| {
            CliError::device(format!(
                "failed to serialize the standard-pack catalog --cut answer: {error}"
            ))
        });
    }
    let refresh = flags.values(REFRESH_FLAG);
    // A flag without its value takes `true` (`FlagArgs::parse_switches`), as `required` reads it.
    if refresh.iter().any(|package_id| package_id == "true") {
        return Err(CliError::usage(format!(
            "missing {REFRESH_FLAG} <package_id>"
        )));
    }
    let displays = if flags.given(DISPLAYS_FLAG) {
        Some(flags.required_path(DISPLAYS_FLAG)?)
    } else {
        None
    };
    // Workflow #477 CV-1: the values file, as the display file; the version, whose one value is 2.
    let values = if flags.given(VALUES_FLAG) {
        Some(flags.required_path(VALUES_FLAG)?)
    } else {
        None
    };
    let version_2 = match flags.values(SCHEMA_VERSION_FLAG).first() {
        None => false,
        Some(version) if version == SCHEMA_VERSION_2 => true,
        Some(_) => {
            return Err(CliError::usage(format!(
                "{SCHEMA_VERSION_FLAG} takes {SCHEMA_VERSION_2}, the one version standard-pack \
                 catalog writes on request"
            )));
        }
    };
    if !plan {
        crate::dry_run_gate::refuse(
            global,
            "standard-pack catalog",
            Some("standard-pack catalog --plan"),
            Value::Null,
        )?;
    }
    let response = write_standard_pack_catalog(StandardPackCatalogRequest {
        root,
        plan,
        refresh,
        displays,
        values,
        version_2,
    })?;
    serde_json::to_value(response).map_err(|error| {
        CliError::device(format!(
            "failed to serialize the standard-pack catalog answer: {error}"
        ))
    })
}

/// Workflow #464 P1: `standard-pack adopt` (module doc). The recording `--record-id` names is the
/// state directory's `record-artifacts/<record>/lab`, as `record stop` left it. Workflow #463
/// AD-1: or, with `--session-state-dir <dir>`, that directory's, which adoption only reads;
/// everything it writes stays under the state directory. Beside `--package`, whose package is read
/// from its path, the option has no meaning: refused `validation_failed` naming it,
/// `argument_problem` `conflicting`, before anything is read, as `--held-reference` is without
/// `--held-reason`.
fn run_adopt(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_switches(args, &ADOPT_SWITCHES);
    if let Some(flag) = flags
        .flags
        .keys()
        .find(|flag| !ADOPT_FLAGS.contains(&flag.as_str()))
    {
        return Err(CliError::usage(format!(
            "standard-pack adopt does not accept {flag}"
        )));
    }
    flags.expect_positionals("standard-pack adopt", 0)?;
    for flag in ADOPT_FLAGS {
        if flags.count(flag) > 1 {
            return Err(CliError::usage(format!(
                "standard-pack adopt takes {flag} once"
            )));
        }
        if flag != "--replace" && flags.given(flag) {
            flags.required(flag)?;
        }
    }
    let decision = adopt_decision(&flags)?;
    let repo = flags.required_path("--repo")?;
    let state_dir = crate::session_state_dir_from_flags(&flags)?;
    let session_state_dir = flags.optional_path(SESSION_STATE_DIR_FLAG);
    let source = match (
        flags.optional("--record-id"),
        flags.optional_path("--package"),
    ) {
        (Some(record_id), None) => {
            let recordings = session_state_dir.unwrap_or_else(|| state_dir.clone());
            AdoptSource::Recording {
                lab_dir: recordings
                    .join("record-artifacts")
                    .join(crate::safe_file_stem(&record_id))
                    .join("lab"),
                record_id,
                session_state_dir: recordings,
            }
        }
        (None, Some(_)) if session_state_dir.is_some() => {
            return Err(conflicting(
                SESSION_STATE_DIR_FLAG,
                "standard-pack adopt takes --session-state-dir only with --record-id <id>: a \
                 package given by --package is read from its path",
            ));
        }
        (None, Some(package)) => AdoptSource::Package(package),
        _ => {
            return Err(CliError::usage(
                "standard-pack adopt takes one of --record-id <id> and --package <path>",
            ));
        }
    };
    let response = standard_pack_adopt(
        StandardPackAdoptRequest {
            repo,
            source,
            decision,
            replace: flags.bool("--replace"),
            dry_run: global.dry_run,
            state_dir,
            at_unix_ms: crate::current_unix_ms(),
        },
        &GitWorktree,
    )?;
    serde_json::to_value(response)
        .map_err(|error| CliError::device(format!("failed to serialize the adoption: {error}")))
}

/// Workflow #463 S3-14: `standard-pack status` (module doc). A flag off [`STATUS_FLAGS`], a
/// positional word, a flag given twice and an option without its value are refused before
/// anything is read; the state directory is `--state-dir`, or actinglab's own, where the trial
/// keeps its records. Workflow #463 S3-15a: with `--installation`, what the line reads of the
/// installation actinglab runs from ([`installation_here`]) is handed to the status; without it
/// the answer is S3-14's.
fn run_status(args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_switches(args, &STATUS_SWITCHES);
    if let Some(flag) = flags
        .flags
        .keys()
        .find(|flag| !STATUS_FLAGS.contains(&flag.as_str()))
    {
        return Err(CliError::usage(format!("{STATUS} does not accept {flag}")));
    }
    flags.expect_positionals(STATUS, 0)?;
    for flag in STATUS_FLAGS {
        if flags.count(flag) > 1 {
            return Err(CliError::usage(format!("{STATUS} takes {flag} once")));
        }
        if flag != INSTALLATION_FLAG && flags.given(flag) {
            flags.required(flag)?;
        }
    }
    let request = StandardPackStatusRequest {
        root: flags.required_path("--root")?,
        repo: flags.optional_path("--repo"),
        package_id: flags.optional("--package-id"),
        state_dir: crate::session_state_dir_from_flags(&flags)?,
    };
    let installation = if flags.bool(INSTALLATION_FLAG) {
        Some(installation_here(&request.root)?)
    } else {
        None
    };
    let response = standard_pack_status_with(&request, installation.as_ref())?;
    serde_json::to_value(response)
        .map_err(|error| CliError::device(format!("failed to serialize the status: {error}")))
}

/// Workflow #463 S3-15a: what `--installation` reads of the installation actinglab runs from,
/// located as every rescue row locates it ([`actingcommand_lab_ops::locate::locate`]), for the
/// game root `root` ([`read_installation`]). A program that runs from no installation is refused
/// by the location's own outcome.
#[cfg(windows)]
fn installation_here(root: &Path) -> CliOutcome<StatusInstallation> {
    let location = actingcommand_lab_ops::locate::locate().map_err(|outcome| {
        refusal(
            &outcome,
            format!("{STATUS} --installation: no installation located"),
            Map::new(),
            ErrorKind::DeviceInstance,
        )
    })?;
    read_installation(&location, root)
}

/// Workflow #463 S3-15a: a build without the rescue module (it is built for Windows only) reads no
/// installation: `package_status_installation_unbuilt`, before anything is read.
#[cfg(not(windows))]
fn installation_here(_root: &Path) -> CliOutcome<StatusInstallation> {
    Err(status_installation_unbuilt())
}

/// Workflow #463 S3-15a (module doc): what `--installation` reads of the installation `location`
/// for the game root `root`, in this order. The rescue module's check of the root
/// (`placements_enabling`): a `--root` that is not the installation's game root of its game is
/// refused there (`package_status_root_not_installed`), before any journal or the game root is read
/// and before the child is started; a root or configuration it cannot read is refused with its
/// outcome. Fix round 1: then the installation's own `actingd suspended` is started, so that its
/// bound runs beside the readings that follow instead of after them: started as `diagnose` starts
/// it (`SuspensionReport::start`, the program of the generation selected now, `--deadline-ms` the
/// budget less its margin) and ended at `diagnose`'s CLI budget. While it runs, the placement
/// journals (the rescue module's one read of them, `InstalledGameRoot::placements`; its refusal
/// waits for the child, which is never left running, then refuses the line with its outcome) and
/// the composed bindings ([`composed_bindings`]) are read. Then its report is read and judged by
/// the one function a diagnosis reads it with (`SuspensionReport::document`, the state root
/// `location`'s): a report not read leaves the pairs not read, with the child's outcome, and
/// refuses nothing; the bindings are used only beside a report that was read. Fix round 1: the
/// child's outcome and the bindings' refusal are given in the detail the process's line is
/// (`ACTINGCOMMAND_DETAIL`; under `codes` their codes-only projection, no text).
#[cfg(windows)]
pub(crate) fn read_installation(
    location: &Location,
    root: &Path,
) -> CliOutcome<StatusInstallation> {
    let journals_refused = |outcome: Outcome| {
        refusal(
            &outcome,
            format!("{STATUS} --installation: the placement journals were not read"),
            Map::new(),
            ErrorKind::DeviceInstance,
        )
    };
    let installed = match placements_enabling(location, root).map_err(journals_refused)? {
        InstalledPlacements::OtherRoot { installed } => {
            return Err(status_root_not_installed(root, installed.as_deref()));
        }
        InstalledPlacements::Installed(installed) => installed,
    };
    let report = SuspensionReport::start(
        Some(location.root.as_path()),
        Instant::now() + CLI_READ_BUDGET,
    );
    let read = match installed.placements() {
        Ok(read) => read,
        Err(outcome) => {
            // The line is refused: the child is waited for (ended at its bound when it still
            // runs, as a diagnosis ends it), and its report is not read.
            drop(report.document(None));
            return Err(journals_refused(outcome));
        }
    };
    let journals = InstallationJournals {
        operations_read: read.operations_read,
        operations_unread: read.operations_unread,
        enabled_by: read
            .enabled_by
            .into_iter()
            .map(|(package_id, by)| {
                (
                    package_id,
                    PlacementAuthorization {
                        reference: by.reference,
                        initiator: by.initiator,
                        at_unix_ms: by.at_unix_ms,
                        operation_id: by.operation_id,
                    },
                )
            })
            .collect(),
    };
    let detail = cli_line::detail().unwrap_or(Detail::Full);
    let in_detail = |outcome: Outcome| match detail {
        Detail::Codes => outcome.codes_only(),
        Detail::Full => outcome,
    };
    let bindings = composed_bindings(location, installed.game()).map_err(in_detail);
    let pairs = match report.document(Some(location.state_root.as_path())) {
        Ok(report) => InstallationPairs::Read { report, bindings },
        Err(unread) => InstallationPairs::ReportNotRead(in_detail(unread.outcome)),
    };
    Ok(StatusInstallation { journals, pairs })
}

/// Workflow #463 S3-15a: the composed bindings of the installation `location`, each catalog task
/// id with the package id it runs, as the Lab's `packs` reads them (`lab_ops::packs`, its
/// installation rows' `package_id` and `task_ids`: the procedures `package.<package_id>` the
/// scheduler workbench composes for the configured instances, by the same composer); its refusal
/// as the outcome. Fix round 1: and the warnings that reading gave which concern the game `game`
/// (`ComposedBindings::warnings`): those that name the game (`game`), and those that name a path
/// (`path`) below its game root under the standard-pack root the reading names.
#[cfg(windows)]
pub(crate) fn composed_bindings(
    location: &Location,
    game: &str,
) -> Result<ComposedBindings, Outcome> {
    let answer = packs::read_with_tables(&location.config, &packs::Query::default())
        .map_err(|error| error.outcome())?;
    let document = serde_json::to_value(answer.packs()).map_err(|error| {
        Outcome::new(ContractCode::ForeignDataError)
            .raw_source(RawSource::Json)
            .raw_text(error.to_string())
    })?;
    let mut tasks = BTreeMap::new();
    for row in document
        .get("installation")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(package_id) = row.get("package_id").and_then(Value::as_str) else {
            continue;
        };
        for task_id in row
            .get("task_ids")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            tasks.insert(task_id.to_owned(), package_id.to_owned());
        }
    }
    let game_root = document
        .get("standard_packs")
        .and_then(|section| section.get("root"))
        .and_then(Value::as_str)
        .map(|root| Path::new(root).join(game));
    let concerns_game = |warning: &&Outcome| {
        warning.value("game").and_then(Value::as_str) == Some(game)
            || warning
                .value("path")
                .and_then(Value::as_str)
                .zip(game_root.as_deref())
                .is_some_and(|(path, below)| Path::new(path).starts_with(below))
    };
    let warnings = answer
        .warnings()
        .iter()
        .filter(concerns_game)
        .cloned()
        .collect();
    Ok(ComposedBindings { tasks, warnings })
}

/// Workflow #463 S3-10: `standard-pack trial` (module doc). The flags' own refusals come first,
/// each naming its flag: a flag the row does not take or a positional word (`unknown`), a flag
/// given twice but `--variable` (`repeated`), an option without its value (`value_missing`,
/// `--authorization` among them), `--instance` or `--package` absent (`required`), a `--variable`
/// as the scan replay refuses it (its own parser, `replay_cli::given_variables`). Fix round 2: a
/// plan asks for no authorization; without `--authorization` it says that the run will require
/// one.
///
/// Workflow #463 S3-11: `--plan` is no longer required. Without it the line is the run (or, with
/// `--collect`, the reading of an earlier run's end): `--collect` or `--wait` beside `--plan`, and
/// `--wait` beside `--collect`, are `conflicting`; a `--collect` that is no request id
/// `not_recognised`, a `--wait` that is no duration `wrong_type`; under the global `--dry-run` the
/// run and `--collect` are `dry_run_unsupported` after the flags, before anything is read. Then
/// everything the plan does, by the same function, then the refusals only the run needs
/// (`check_trial_run`), and only then the Runtime is reached ([`TrialRun`]).
fn run_trial(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let flags = FlagArgs::parse_switches(args, &TRIAL_SWITCHES);
    if let Some(flag) = flags
        .flags
        .keys()
        .find(|flag| !TRIAL_FLAGS.contains(&flag.as_str()))
    {
        return Err(trial_refused(flag, ArgumentProblem::Unknown));
    }
    if let Some(word) = flags.positionals.first() {
        return Err(trial_refused(word, ArgumentProblem::Unknown));
    }
    if let Some(flag) = TRIAL_FLAGS
        .into_iter()
        .find(|flag| *flag != "--variable" && flags.count(flag) > 1)
    {
        return Err(trial_refused(flag, ArgumentProblem::Repeated));
    }
    let plan_only = flags.bool("--plan");
    if let Some(flag) = [COLLECT_FLAG, WAIT_FLAG].into_iter().find(|flag| {
        flags.given(flag) && (plan_only || (*flag == WAIT_FLAG && flags.given(COLLECT_FLAG)))
    }) {
        return Err(trial_refused(flag, ArgumentProblem::Conflicting));
    }
    let instance = global
        .instance
        .clone()
        .filter(|instance| !instance.trim().is_empty())
        .ok_or_else(|| trial_refused("--instance", ArgumentProblem::Required))?;
    let package = trial_value(&flags, "--package")?
        .ok_or_else(|| trial_refused("--package", ArgumentProblem::Required))?;
    let authorization = trial_value(&flags, "--authorization")?;
    let expect = trial_value(&flags, "--expect")?;
    let root = trial_value(&flags, "--root")?.map(PathBuf::from);
    trial_value(&flags, "--state-dir")?;
    let collect = match trial_value(&flags, COLLECT_FLAG)? {
        Some(id) => Some(
            run_evidence::parse_request_id(&id)
                .map(|request_id| (id, request_id))
                .ok_or_else(|| trial_refused(COLLECT_FLAG, ArgumentProblem::NotRecognised))?,
        ),
        None => None,
    };
    let wait_for = match trial_value(&flags, WAIT_FLAG)? {
        Some(text) => Some(
            parse_duration(&text)
                .ok_or_else(|| trial_refused(WAIT_FLAG, ArgumentProblem::WrongType))?,
        ),
        None => None,
    };
    let variables = crate::replay_cli::given_variables(&flags, TRIAL)?;
    if !plan_only {
        crate::dry_run_gate::refuse(
            global,
            TRIAL,
            Some("standard-pack trial --plan"),
            Value::Null,
        )?;
    }
    let request = StandardPackTrialRequest {
        package: PathBuf::from(package),
        instance,
        authorization,
        variables,
        expect,
        root,
        state_dir: crate::session_state_dir_from_flags(&flags)?,
    };
    let answer = plan_standard_pack_trial(&request)?;
    let encode_failed = |error: serde_json::Error| {
        CliError::device(format!("failed to serialize the trial plan: {error}"))
    };
    if plan_only {
        return serde_json::to_value(&answer).map_err(encode_failed);
    }
    let plan = serde_json::to_value(&answer.plan).map_err(encode_failed)?;
    let run = TrialRun {
        kept: check_trial_run(&answer)?,
        request: &request,
        answer: &answer,
        plan,
    };
    let client = RuntimeClient::connect(crate::lab_client_config(crate::runtime_state_root()?))
        .map_err(crate::runtime_slice_cli::map_runtime_error)?;
    match collect {
        Some((id, request_id)) => run.collect(&client, &id, request_id),
        None => run.send(&client, wait_for),
    }
}

/// Workflow #463 S3-11: one trial's run, after its plan and the refusals only the run needs
/// (contracts/standard-pack-trial.md, "The run").
struct TrialRun<'a> {
    /// The trial as the line asked for it.
    request: &'a StandardPackTrialRequest,
    /// Its plan, as `--plan` answers it.
    answer: &'a StandardPackTrialAnswer,
    /// The plan as the record keeps it, with the authorization the run is sent under.
    kept: TrialRecordPlan,
    /// The plan as the answer shows it.
    plan: Value,
}

impl TrialRun<'_> {
    /// Sends the trial's one run on `client`: the request `run start` sends, by its own function,
    /// for the package directory tried, waited for as `run start` waits (to its receipt, the run's
    /// deadline bounding it, or up to `wait_for`); then its end, read as `run show` reads it, is
    /// answered and recorded ([`Self::ended`]). Nothing is ever sent again: a wait that ends first
    /// is `command_wait_expired`, a Runtime that refused the run answers its refusal, and after a
    /// result that is not known (no receipt came back) the end is read on the same connection,
    /// which, lost, answers at once with the client's failure; each names the request id, and
    /// those whose run may still end name the line that reads it later.
    fn send(&self, client: &RuntimeClient, wait_for: Option<Duration>) -> CliOutcome<Value> {
        let mut params = Map::new();
        params.insert(
            "instance".to_owned(),
            Value::String(self.answer.plan.instance.clone()),
        );
        params.insert(
            "package".to_owned(),
            Value::String(self.answer.plan.package.clone()),
        );
        // Workflow #463 S3-8, S3-9: the values given, as `run start`'s `--variable` takes them, so
        // that its own parser reads them into the request; none without one.
        if !self.request.variables.is_empty() {
            params.insert("variable".to_owned(), variable_words(self.request));
        }
        // Workflow #482 T: the prerequisite packages of the same checkout, each by its directory,
        // as `run start`'s `--prerequisite` takes them; none without one.
        if !self.answer.plan.prerequisites.is_empty() {
            params.insert(
                "prerequisite".to_owned(),
                prerequisite_words(&self.answer.plan),
            );
        }
        let prepared = run_start_prepared(&params, client).map_err(|exit| self.not_sent(&exit))?;
        let request_id = prepared.request_id();
        let correlation_id = prepared.correlation_id();
        let id = run_evidence::id_text(&request_id);
        let submitted = match wait_for {
            None => client.submit_prepared(prepared),
            Some(wait_for) => {
                let submitter = client.clone();
                match wait_at_most(wait_for, move || submitter.submit_prepared(prepared)) {
                    Waited::Done(submitted) => submitted,
                    Waited::Expired => {
                        let (_, outcome) = wait::expired(
                            ContractLocation::RunContainedTask,
                            wait_for,
                            Some(request_id),
                            Some(correlation_id),
                        );
                        return Err(self.unread(
                            &outcome,
                            format!(
                                "the trial's run {id} was sent and has not answered within \
                                 {wait_for:?}; it goes on in the Runtime and no record was \
                                 written: read its end later with the line in next"
                            ),
                            &id,
                            true,
                        ));
                    }
                }
            }
        };
        // A receipt without a terminal: the Runtime refused the run, which never ran.
        if let Err(error) = &submitted
            && error.committed_receipt().is_none()
            && error.received_receipt().is_some()
        {
            return Err(refusal(
                &error.outcome(),
                error.to_string(),
                self.members(true, Some(&id)),
                ErrorKind::DeviceInstance,
            ));
        }
        // Workflow #463 S3-8, S3-9 fix round 1: nothing of the run's receipt came back, not even
        // its header (the connection that carried the run ended first): the Runtime confirmed
        // nothing of the run.
        let unconfirmed = submitted.as_ref().is_err_and(|error| {
            error.received_receipt().is_none() && error.receipt_header_io().is_some()
        });
        // Otherwise the end is read: after a receipt, and after a result that is not known (no
        // receipt came back), on the same connection, which, lost, answers the read with the
        // client's failure at once and sends nothing.
        let run = run_show::read(client, RunKey::RequestId(request_id)).map_err(|error| {
            if unconfirmed {
                self.unconfirmed(&error.outcome(), error.to_string(), &id)
            } else {
                self.unread(&error.outcome(), error.to_string(), &id, true)
            }
        })?;
        self.ended(client, &id, request_id, run, true)
    }

    /// Workflow #463 S3-11: `--collect <request_id>`: sends nothing; reads the run `request_id` as
    /// `run show` reads it, after one status read that resolves the trial's instance; a run whose
    /// facts do not name the trial's package or its instance is `trial_collect_mismatch`; then its
    /// end is answered and recorded as a sent run's is ([`Self::ended`]). Fix round 2: so is a run
    /// that this command cannot have sent ([`sent_otherwise`]): the scheduler's, one whose request's
    /// origin is not recorded, or one sent by hand on another channel than the Lab's. An ordinary
    /// `run start` of the same package on the Lab's channel is not told apart: nothing the run's
    /// facts hold names the command that sent it.
    fn collect(
        &self,
        client: &RuntimeClient,
        id: &str,
        request_id: RequestId,
    ) -> CliOutcome<Value> {
        let plan = &self.answer.plan;
        let relayed = |error: RuntimeClientError| {
            refusal(
                &error.outcome(),
                error.to_string(),
                self.members(false, Some(id)),
                ErrorKind::DeviceInstance,
            )
        };
        let status = client.status().map_err(relayed)?;
        let instance =
            instance_selector::select(status.instances(), &plan.instance).map_err(|miss| {
                refusal(
                    &miss.outcome(&plan.instance),
                    format!(
                        "the Runtime's status names no single instance {}",
                        plan.instance
                    ),
                    self.members(false, Some(id)),
                    ErrorKind::DeviceInstance,
                )
            })?;
        let run = run_show::read(client, RunKey::RequestId(request_id))
            .map_err(|error| self.unread(&error.outcome(), error.to_string(), id, false))?;
        if run.state != ContainedRunState::NotFound {
            let problem = if run.package_label.as_deref() != Some(plan.package_id.as_str()) {
                Some(TrialCollectProblem::OtherPackage)
            } else if run.instance_id != Some(instance.instance_id()) {
                Some(TrialCollectProblem::OtherInstance)
            } else {
                sent_otherwise(run.dispatch, run.origin)
            };
            if let Some(problem) = problem {
                return Err(refusal(
                    &Outcome::new(ResourceToolingCode::TrialCollectMismatch)
                        .request_id(id)
                        .trial_collect_problem(problem),
                    format!(
                        "the run {id} is not a trial's run of {} on {} ({}): give --collect the \
                         request id this trial's own answer named",
                        plan.package_id,
                        plan.instance,
                        problem.as_str()
                    ),
                    self.members(false, Some(id)),
                    ErrorKind::UsageValidation,
                ));
            }
        }
        self.ended(client, id, request_id, run, false)
    }

    /// Workflow #463 S3-11: the end of the run `id` as `run show` read it (`run`): with its terminal
    /// and the time the ledger recorded that terminal (one read of that record by its request and
    /// its sequence: the time names the record, so a run is recorded under one name), the record
    /// is written once by the resource tooling's writer and the answer is `{sent, plan,
    /// request_id, run_id?, end: {state, outcome_key?, final_page?, failure_code?,
    /// failure_values?}, unresolved_readings?, unresolved_readings_unread?, passed_over?,
    /// passed_over_unread?, expected?, matched?, record, part_left?, warnings?}` (Workflow #482 6a:
    /// the readings the run left unresolved, and K1-V what its steps passed over, as `run show`
    /// answers them, read after the terminal's record and before the writer; they change neither
    /// the end nor the record). A run that ended
    /// normally succeeds (another end than `--expect` named is `matched` false with the warning
    /// `trial_end_unexpected`); a failed or cancelled run is refused with its own code and values
    /// beside the same members, as `run start` answers a failed run. Without a terminal, or
    /// without its record, nothing is written ([`Self::no_end`], [`Self::terminal_unrecorded`]).
    /// A refused write answers the writer's code beside the same members.
    ///
    /// Fix round 2: one run, one record: before the writer, a record of the run `id` among the
    /// package's records, whatever content it names, is `trial_record_exists` naming it, and
    /// nothing is written. A refusal of that reading or of the writer carries `next`, since the run
    /// happened and only its record is missing. Whether the run failed is read from its end state as
    /// `run show` names it, never from whether its terminal names a code: a failed or cancelled run
    /// whose terminal names none is `trial_end_uncoded`, its record written.
    fn ended(
        &self,
        client: &RuntimeClient,
        id: &str,
        request_id: RequestId,
        run: ContainedRunStatus,
        sent: bool,
    ) -> CliOutcome<Value> {
        let state = run.state;
        let Some(terminal) = run.terminal else {
            return Err(self.no_end(id, state, sent));
        };
        let recorded = client
            .query_events(
                EventQuery {
                    request_id: Some(request_id),
                    from_sequence: Some(terminal.sequence),
                    to_sequence: Some(terminal.sequence),
                    ..EventQuery::default()
                },
                ProjectionProfile::Forensic,
            )
            .map_err(|error| self.unread(&error.outcome(), error.to_string(), id, sent))?;
        let Some(at_unix_ms) = recorded
            .iter()
            .find(|event| event.sequence == terminal.sequence)
            .map(|event| event.timestamp_unix_ms)
        else {
            return Err(self.terminal_unrecorded(id, state, sent));
        };
        // Workflow #482 6a: the readings the run left unresolved, from its task diagnostic stream,
        // shown beside its end; neither the end nor the record changes for them.
        let readings = unresolved_readings::read_ended(client, request_id, terminal.sequence);
        let record = PackTrialRecord::of_run(
            self.kept.clone(),
            at_unix_ms,
            id.to_owned(),
            run.run_id.map(|run_id| run_evidence::id_text(&run_id)),
            TrialRunEnd {
                outcome: terminal.outcome,
                outcome_key: terminal.outcome_key,
                final_page: terminal.final_page,
                failure_code: terminal.failure_code,
                failure_values: terminal.failure_values,
            },
        );
        let mut members = self.members(sent, Some(id));
        if let Some(run_id) = &record.run_id {
            members.insert("run_id".to_owned(), json!(run_id));
        }
        members.insert("end".to_owned(), end_answer(state, &record.end));
        unresolved_readings::insert(&mut members, &readings);
        if let Some(expected) = &record.plan.expect {
            members.insert("expected".to_owned(), json!(expected));
        }
        if let Some(matched) = record.matched {
            members.insert("matched".to_owned(), json!(matched));
        }
        let mut warnings = record.unexpected_end().into_iter().collect::<Vec<_>>();
        let state_dir = &self.request.state_dir;
        match trial_record_of_run(state_dir, &record.plan.package_id, id) {
            Ok(None) => {}
            Ok(Some(kept)) => {
                return Err(refusal(
                    &Outcome::new(ResourceToolingCode::TrialRecordExists).path(&kept),
                    format!(
                        "the run {id} is recorded already, in {}: a run has one record, whatever \
                         the package directory holds now; nothing was written",
                        kept.display()
                    ),
                    members,
                    ErrorKind::UsageValidation,
                ));
            }
            Err(error) => return Err(self.not_recorded(error, members, id)),
        }
        let written = match write_trial_record(state_dir, &record) {
            Ok(written) => written,
            Err(error) => return Err(self.not_recorded(error, members, id)),
        };
        members.insert(
            "record".to_owned(),
            Value::String(written.path.display().to_string()),
        );
        if let Some(part) = &written.part_left {
            members.insert(
                "part_left".to_owned(),
                Value::String(part.display().to_string()),
            );
        }
        warnings.extend(written.warnings);
        if !warnings.is_empty() {
            members.insert("warnings".to_owned(), json!(warnings));
        }
        if state == ContainedRunState::Succeeded {
            return Ok(Value::Object(members));
        }
        let Some(failed) = &record.end.failure_code else {
            let word = run_state_word(state);
            return Err(refusal(
                &Outcome::new(ResourceToolingCode::TrialEndUncoded)
                    .request_id(id)
                    .run_state(word),
                format!(
                    "the trial's run {id} ended {} and its terminal names no failure code; its \
                     record is {}",
                    word.as_str(),
                    written.path.display()
                ),
                members,
                ErrorKind::DeviceInstance,
            ));
        };
        members.insert(
            "outcome".to_owned(),
            json!({"code": failed, "values": record.end.failure_values}),
        );
        Err(CliError::new(
            ErrorKind::DeviceInstance,
            failed.as_str(),
            format!(
                "the trial's run {id} ended {} with {}; its record is {}",
                run_state_word(state).as_str(),
                failed.as_str(),
                written.path.display()
            ),
            &[],
        )
        .with_details(Value::Object(members)))
    }

    /// The members every answer of the run carries: `sent`, `plan`, and the run's `request_id`
    /// once it has one.
    fn members(&self, sent: bool, request_id: Option<&str>) -> Map<String, Value> {
        let mut members = Map::new();
        members.insert("sent".to_owned(), Value::Bool(sent));
        members.insert("plan".to_owned(), self.plan.clone());
        if let Some(request_id) = request_id {
            members.insert(
                "request_id".to_owned(),
                Value::String(request_id.to_owned()),
            );
        }
        members
    }

    /// The refusal `outcome` (`message`) of a run `id` whose end was not read, so that no record
    /// was written: the members and `next`, the line that reads the end later.
    fn unread(&self, outcome: &Outcome, message: String, id: &str, sent: bool) -> CliError {
        let mut members = self.members(sent, Some(id));
        members.insert("next".to_owned(), self.collect_line(id));
        refusal(outcome, message, members, ErrorKind::DeviceInstance)
    }

    /// Workflow #463 S3-8, S3-9 fix round 1: the refusal `outcome` (`message`) of the run `id`
    /// whose connection ended before any of its receipt came back, so that the Runtime confirmed
    /// nothing of it and its end could not be read: the members and `next`, which names no line
    /// that reads the end later (a Runtime that never accepted the run would answer it `not_found`
    /// for ever) but what is known, `unconfirmed` `no_receipt` (vocabulary
    /// `trial_run_unconfirmed`). The client cannot tell a Runtime below `runtime-client` revision 11,
    /// which ends the connection of a run with values without running anything, from one that
    /// stopped while the run was in it; no probe of the Runtime's revision is made.
    fn unconfirmed(&self, outcome: &Outcome, message: String, id: &str) -> CliError {
        let mut members = self.members(true, Some(id));
        members.insert(
            "next".to_owned(),
            json!({"unconfirmed": TrialRunUnconfirmed::NoReceipt.as_str()}),
        );
        refusal(
            outcome,
            format!(
                "the trial's run {id} was sent and its connection ended before any of its receipt \
                 came back: the Runtime confirmed nothing of it, so whether it was accepted or \
                 started is not known, and no record was written; a Runtime below runtime-client \
                 revision 11 ends the connection so on a run with values: {message}"
            ),
            members,
            ErrorKind::DeviceInstance,
        )
    }

    /// The run `id` read in `state` without a terminal, so that no record was written (fix round 2:
    /// each cause its own code, as the next step differs). A run interrupted by a later Runtime
    /// start or takeover, or whose lease was released or expired (RUN-LEASE-END), without a
    /// terminal (`interrupted_unterminated`) is `trial_run_interrupted`, without `next`:
    /// it has no end to record, and nothing this command does gives it one. Any other state
    /// (`not_found`, `admitted`, `running`) is a run that has not ended yet, or has no fact yet:
    /// `trial_end_unread` with `run_state` and `next`, the line that reads it again later.
    fn no_end(&self, id: &str, state: ContainedRunState, sent: bool) -> CliError {
        let word = run_state_word(state);
        let mut error = match state {
            ContainedRunState::InterruptedUnterminated => refusal(
                &Outcome::new(ResourceToolingCode::TrialRunInterrupted).request_id(id),
                format!(
                    "the run {id} was interrupted: the Runtime started or took over after its first \
                     fact, or its lease was released or expired, and it has no terminal, so it has \
                     no end to record; no record was written"
                ),
                self.members(sent, Some(id)),
                ErrorKind::DeviceInstance,
            ),
            _ => self.unread(
                &Outcome::new(ResourceToolingCode::TrialEndUnread)
                    .request_id(id)
                    .run_state(word),
                format!(
                    "the run {id} reads {} and has not ended yet: no record was written; read it \
                     again later with the line in next",
                    word.as_str()
                ),
                id,
                sent,
            ),
        };
        if let Some(Value::Object(details)) = error.details.as_mut() {
            details.insert("end".to_owned(), json!({"state": state}));
        }
        error
    }

    /// Fix round 2: `trial_terminal_unrecorded`: the run `id` read in `state` names its terminal,
    /// but the read of the ledger's record of that terminal, by its request and its sequence, did
    /// not find it, so no record was written; the next step is to look at the run's facts in the
    /// ledger, so the answer carries no `next`.
    fn terminal_unrecorded(&self, id: &str, state: ContainedRunState, sent: bool) -> CliError {
        let word = run_state_word(state);
        let mut members = self.members(sent, Some(id));
        members.insert("end".to_owned(), json!({"state": state}));
        refusal(
            &Outcome::new(ResourceToolingCode::TrialTerminalUnrecorded)
                .request_id(id)
                .run_state(word),
            format!(
                "the run {id} reads {} with a terminal, but the ledger's record of that terminal was \
                 not found at its sequence: no record was written; look at the run's facts in the \
                 ledger",
                word.as_str()
            ),
            members,
            ErrorKind::DeviceInstance,
        )
    }

    /// Fix round 2: the refusal `error` of the reading of the package's records or of the writer,
    /// beside `members` and `next`, the line that records the run `id` later: the run happened and
    /// only its record is missing.
    fn not_recorded(&self, error: CliError, mut members: Map<String, Value>, id: &str) -> CliError {
        members.insert("next".to_owned(), self.collect_line(id));
        beside(error, members)
    }

    /// The refusal of a run that was not sent: the line `run start`'s own function answered
    /// (`exit`), its outcome on top, beside the plan.
    fn not_sent(&self, exit: &Exit) -> CliError {
        let outcome = match &exit.line {
            Ok(line) => line.get("outcome").cloned(),
            Err(_) => None,
        }
        .unwrap_or_else(|| cli_line::outcome_value(&Exit::output_failed(), Detail::Full));
        let message = exit
            .developer
            .as_ref()
            .and_then(|developer| developer.text.clone())
            .or_else(|| exit.line.as_ref().err().cloned())
            .unwrap_or_else(|| "the trial's run was not sent".to_owned());
        let code = outcome
            .get("code")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| Exit::output_failed().code().as_str().to_owned());
        let mut members = self.members(false, None);
        members.insert("outcome".to_owned(), outcome);
        CliError::new(ErrorKind::DeviceInstance, code, message, &[])
            .with_details(Value::Object(members))
    }

    /// The line that reads the end of the run `request_id` later and records it, as the words of
    /// actinglab's command line after the program's name: the trial's own arguments with
    /// `--collect <request_id>` (`{collect: [...]}`).
    fn collect_line(&self, request_id: &str) -> Value {
        let plan = &self.answer.plan;
        let mut words = vec![
            "standard-pack".to_owned(),
            "trial".to_owned(),
            "--instance".to_owned(),
            plan.instance.clone(),
            "--package".to_owned(),
            plan.package.clone(),
            "--authorization".to_owned(),
            self.kept.authorization.clone(),
        ];
        // Workflow #463 S3-8, S3-9: the values the run was sent with, so that the record the
        // later line writes names them.
        for (name, value) in &self.request.variables {
            words.extend(["--variable".to_owned(), format!("{name}={value}")]);
        }
        if let Some(expected) = &plan.expect {
            words.extend(["--expect".to_owned(), expected.clone()]);
        }
        if let Some(root) = &self.request.root {
            words.extend(["--root".to_owned(), root.display().to_string()]);
        }
        words.extend([
            "--state-dir".to_owned(),
            self.request.state_dir.display().to_string(),
            COLLECT_FLAG.to_owned(),
            request_id.to_owned(),
        ]);
        json!({"collect": words})
    }
}

/// Workflow #463 S3-11: the refusal of a trial's run with `outcome` on top (its code the error's
/// code, its envelope the details' `outcome`, as actinglab's line reads it) and `members` beside
/// it, of the class `class`.
fn refusal(
    outcome: &Outcome,
    message: String,
    mut members: Map<String, Value>,
    class: ErrorKind,
) -> CliError {
    members.insert(
        "outcome".to_owned(),
        cli_line::outcome_value(outcome, Detail::Full),
    );
    CliError::new(class, outcome.code().as_str(), message, &[]).with_details(Value::Object(members))
}

/// Workflow #463 S3-11: the refusal `error` of the resource tooling (the writer's) with `members`
/// beside its own details, which keep its outcome.
fn beside(mut error: CliError, members: Map<String, Value>) -> CliError {
    let mut details = match error.details.take() {
        Some(Value::Object(details)) => details,
        _ => Map::new(),
    };
    for (name, value) in members {
        details.entry(name).or_insert(value);
    }
    error.with_details(Value::Object(details))
}

/// Workflow #463 S3-8, S3-9: the values the trial `request` gives, each `<name>=<json>` (the value
/// as compact JSON), in the order given: the parameter `variable` of `run start`, as its command
/// line and its MCP tool hand it on.
fn variable_words(request: &StandardPackTrialRequest) -> Value {
    Value::Array(
        request
            .variables
            .iter()
            .map(|(name, value)| Value::String(format!("{name}={value}")))
            .collect(),
    )
}

/// Workflow #482 T: the prerequisite packages the plan `plan` carries, each
/// `<package_id>=<directory>`, outermost first: the parameter `prerequisite` of `run start`, as
/// its command line and its MCP tool hand it on.
fn prerequisite_words(plan: &TrialPlan) -> Value {
    Value::Array(
        plan.prerequisites
            .iter()
            .map(|carried| Value::String(format!("{}={}", carried.package_id, carried.package)))
            .collect(),
    )
}

/// Workflow #463 S3-11: the end a trial's answer shows: the run's state as `run show` names it and
/// its terminal's `outcome_key`, `final_page`, `failure_code` and `failure_values`, each when it
/// has one.
fn end_answer(state: ContainedRunState, end: &TrialRunEnd) -> Value {
    let mut answer = Map::new();
    answer.insert("state".to_owned(), json!(state));
    if let Some(outcome_key) = &end.outcome_key {
        answer.insert("outcome_key".to_owned(), json!(outcome_key));
    }
    if let Some(final_page) = &end.final_page {
        answer.insert("final_page".to_owned(), json!(final_page));
    }
    if let Some(failure_code) = &end.failure_code {
        answer.insert("failure_code".to_owned(), json!(failure_code));
    }
    if !end.failure_values.is_empty() {
        answer.insert(
            "failure_values".to_owned(),
            Value::Object(end.failure_values.clone()),
        );
    }
    Value::Object(answer)
}

/// Workflow #463 S3-11 fix round 2: why a run of the trial's package on its instance was not sent by
/// this command, as far as its facts tell (`dispatch` and `origin`, which its request's origin
/// record gives); `None` for a run sent by hand on the Lab's channel, as a trial's run is sent. An
/// ordinary `run start` on the Lab's channel answers `None` too: its facts name no command.
fn sent_otherwise(dispatch: RunDispatch, origin: RunOrigin) -> Option<TrialCollectProblem> {
    match (dispatch, origin) {
        (RunDispatch::Manual, RunOrigin::Lab) => None,
        (RunDispatch::Scheduled, _) => Some(TrialCollectProblem::Scheduled),
        (RunDispatch::Unknown, _) => Some(TrialCollectProblem::OriginUnknown),
        (RunDispatch::Manual, _) => Some(TrialCollectProblem::OtherChannel),
    }
}

/// Workflow #463 S3-11: a run's state as the word of the vocabulary `run_state`, which names the
/// same states.
fn run_state_word(state: ContainedRunState) -> RunState {
    match state {
        ContainedRunState::NotFound => RunState::NotFound,
        ContainedRunState::Admitted => RunState::Admitted,
        ContainedRunState::Running => RunState::Running,
        ContainedRunState::Succeeded => RunState::Succeeded,
        ContainedRunState::Failed => RunState::Failed,
        ContainedRunState::Cancelled => RunState::Cancelled,
        ContainedRunState::InterruptedUnterminated => RunState::InterruptedUnterminated,
    }
}

/// Workflow #463 S3-10: the refusal of the word `word` of a `standard-pack trial` line, as the CLI
/// module refuses a row's short words (`validation_failed` with `argument` and
/// `argument_problem`).
fn trial_refused(word: &str, problem: ArgumentProblem) -> CliError {
    crate::cli_module::refused_word(TRIAL, word, problem)
}

/// Workflow #463 S3-10: the value of the option `flag`, `None` when it is not given; given without
/// a value, or with a blank one, it is refused `value_missing`.
fn trial_value(flags: &FlagArgs, flag: &str) -> CliOutcome<Option<String>> {
    match flags.optional(flag) {
        None => Ok(None),
        Some(value) if value == "true" || value.trim().is_empty() => {
            Err(trial_refused(flag, ArgumentProblem::ValueMissing))
        }
        Some(value) => Ok(Some(value)),
    }
}

/// Workflow #463 S3-4: the decision of `standard-pack adopt`, taken from its flags before anything
/// is read or written: `--decide <decision.json>`, the document at that path; or `--held-reason
/// <text> [--held-reference <text>]`, the decision of the class `held` from the two texts as given,
/// which the resource tooling builds as that document and reads by the document's reader, so that
/// the texts are checked as a document's are. `--decide` beside either is refused naming the held
/// flag, and `--held-reference` without `--held-reason`, which it needs, naming itself.
fn adopt_decision(flags: &FlagArgs) -> CliOutcome<Option<AdoptDecision>> {
    match (
        flags.optional_path(DECIDE_FLAG),
        flags.optional(HELD_REASON_FLAG),
        flags.optional(HELD_REFERENCE_FLAG),
    ) {
        (Some(_), Some(_), _) => Err(conflicting(
            HELD_REASON_FLAG,
            "standard-pack adopt takes --decide <decision.json> or --held-reason <text>, not both",
        )),
        (Some(_), None, Some(_)) => Err(conflicting(
            HELD_REFERENCE_FLAG,
            "standard-pack adopt takes --held-reference only with --held-reason <text>, and \
             neither with --decide <decision.json>",
        )),
        (None, None, Some(_)) => Err(conflicting(
            HELD_REFERENCE_FLAG,
            "standard-pack adopt takes --held-reference only with --held-reason <text>",
        )),
        (Some(document), None, None) => Ok(Some(AdoptDecision::Document(document))),
        (None, Some(rationale), reference) => Ok(Some(AdoptDecision::Held {
            rationale,
            reference,
        })),
        (None, None, None) => Ok(None),
    }
}

/// Workflow #463 S3-4: `flag` refused beside a flag it excludes, or without one it needs, as the
/// command line's other conflicts are: `validation_failed` naming it, `argument_problem`
/// `conflicting`.
fn conflicting(flag: &str, message: &str) -> CliError {
    let problem = ArgumentProblem::Conflicting.as_str();
    CliError::usage(message).with_details(json!({
        "argument": flag,
        "argument_problem": problem,
        "arguments": [{"argument": flag, "argument_problem": problem}],
    }))
}

/// The checkout's version control as adopt asks it: `git status --porcelain=v1 -z
/// --untracked-files=all -- <relative>` in `--repo`, which writes nothing (`GIT_OPTIONAL_LOCKS=0`,
/// no index refresh); the variables that would point git at another repository, work tree or
/// index are not passed on.
struct GitWorktree;

impl AdoptWorktree for GitWorktree {
    fn changes_under(&self, repo: &Path, relative: &str) -> Result<Vec<String>, Outcome> {
        let mut command = Command::new("git");
        command
            .current_dir(repo)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args([
                "-c",
                "core.quotepath=off",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--",
            ])
            .arg(relative)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for variable in REDIRECTING_VARIABLES {
            command.env_remove(variable);
        }
        actingcommand_lab_ops::child::hide_window(&mut command);
        let output = command
            .output()
            .map_err(|error| Outcome::from_io_error(&error, IoOp::Spawn))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let mut end = stderr.len().min(RAW_TEXT_LIMIT);
            while !stderr.is_char_boundary(end) {
                end -= 1;
            }
            let mut cause = Outcome::new(ContractCode::ForeignOtherError)
                .raw_source(RawSource::Process)
                .raw_text(&stderr[..end]);
            if end < stderr.len() {
                cause = cause.raw_text_truncated(true);
            }
            if let Some(exit) = output.status.code() {
                cause = cause.exit_code(exit);
            }
            return Err(cause);
        }
        Ok(changed_paths(&output.stdout))
    }

    fn lab(&self) -> &dyn AdoptLab {
        &LabAdoption
    }
}

/// Workflow #463 AC-1 (`contracts/standard-pack-authoring.md`, "The cases" and "One judgement of
/// the recording"): the Lab's own parts `standard-pack adopt` calls, each with the process's OCR
/// (`offline_ocr::lab_ocr`), as `record ready` and `resource regression` have it.
pub(crate) struct LabAdoption;

impl AdoptLab for LabAdoption {
    /// `record ready`'s one function on the recording by its id (`record_ready_by_id`), with no
    /// option given: adoption has no instance. Fix round 1: its refusal told apart by the word it
    /// carries ([`ready_refused`]); an answer that does not serialize is a failure of its own.
    fn recording_ready(
        &self,
        state_dir: &Path,
        record_id: &str,
    ) -> Result<RecordingReady, ReadyRefused> {
        let ready = record_ready_by_id(
            state_dir,
            record_id,
            &RecordStopOptions::default(),
            crate::offline_ocr::lab_ocr(),
        )
        .map_err(ready_refused)?;
        let answer = serde_json::to_value(&ready).map_err(|error| {
            ReadyRefused::Failed(LabError::device(format!(
                "the answer of record ready does not serialize: {error}"
            )))
        })?;
        Ok(RecordingReady {
            packaged: ready.is_packaged(),
            answer,
        })
    }

    /// The package directory admitted once as `resource regression` admits a checkout's package
    /// (`RegressionPackage::load`), and each case read and run on it as `resource regression`
    /// reads and runs a case of a checkout (fix round 1: its one reading, [`case_of_directory`]),
    /// every case taken; the cases that did not pass listed by its one rule ([`not_passed`]), each
    /// row by the directory adoption writes it to.
    fn run_cases(&self, package_dir: &Path, cases: &[AdoptCaseAt]) -> LabResult<AdoptCasesRun> {
        let mut package = AdoptedPackage(RegressionPackage::load(
            package_dir,
            crate::offline_ocr::lab_ocr(),
        ));
        let mut runs = Vec::new();
        let mut read = Vec::new();
        for case in cases {
            let CaseRead { verdict, files } = case_of_directory(&case.directory, &mut package)
                .ok_or_else(|| {
                    LabError::device(format!(
                        "the case {} of the recording was not read",
                        case.directory.display()
                    ))
                })?;
            runs.push(case_run(&verdict, files));
            read.push(CaseRun {
                path: case.path.clone(),
                verdict,
            });
        }
        let NotPassed { total, rows } = not_passed(&read);
        let listed = rows
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| {
                LabError::device(format!(
                    "the rows of the cases that did not pass do not serialize: {error}"
                ))
            })?;
        Ok(AdoptCasesRun {
            runs,
            not_passed: total,
            listed,
        })
    }
}

/// Workflow #463 AC-1 fix round 1 (the coordinator's ruling): `record ready`'s refusal of a
/// recording as adoption decides by it, by the word that refusal carries (`details.reason`,
/// `contracts/lab-recording.md`): `lab_recording_unreadable`, a `recording.json` that does not
/// decode as the Lab writes it, is [`ReadyRefused::Unreadable`]; every other refusal is
/// [`ReadyRefused::Failed`].
fn ready_refused(error: LabError) -> ReadyRefused {
    let unreadable = error
        .details
        .as_ref()
        .and_then(|details| details.get(LAB_UNAVAILABLE_WORD))
        .and_then(Value::as_str)
        == Some(LAB_RECORDING_UNREADABLE);
    if unreadable {
        ReadyRefused::Unreadable(error)
    } else {
        ReadyRefused::Failed(error)
    }
}

/// Workflow #463 AC-1 fix round 1: the member of the details of the Lab's refusal of a recording
/// that names why it is unavailable, and its word for a `recording.json` that does not decode.
const LAB_UNAVAILABLE_WORD: &str = "reason";
const LAB_RECORDING_UNREADABLE: &str = "lab_recording_unreadable";

/// Workflow #463 AC-1 fix round 1: the one package an adoption's cases are run on, as the runner
/// admitted it, whatever package a case names; every case is taken.
struct AdoptedPackage(Result<RegressionPackage, RegressionCheck>);

impl CasePackages for AdoptedPackage {
    fn package(&mut self, _package_id: &str) -> &Result<RegressionPackage, RegressionCheck> {
        &self.0
    }
}

/// Workflow #463 AC-1: `verdict` as adoption decides by it, with `files`. A case not proven whole
/// (`partial`, `not_run`) carries the runner's word for its verdict and its words for the checks
/// that did not run, each once.
fn case_run(verdict: &RegressionCaseVerdict, files: Vec<(String, Vec<u8>)>) -> AdoptCaseRun {
    let decided = match verdict.verdict {
        RegressionVerdict::Passed => AdoptCaseVerdict::Passed,
        RegressionVerdict::Failed => AdoptCaseVerdict::Failed,
        RegressionVerdict::Partial | RegressionVerdict::NotRun => AdoptCaseVerdict::NotProven {
            verdict: verdict.verdict.as_str().to_owned(),
            reasons: verdict
                .checks
                .iter()
                .filter_map(|check| check.reason)
                .map(|reason| reason.as_str().to_owned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        },
    };
    AdoptCaseRun {
        verdict: decided,
        files,
    }
}

/// The paths of a `git status --porcelain=v1 -z` answer: each entry `XY <path>`, a rename's or a
/// copy's source following it as a field of its own.
fn changed_paths(stdout: &[u8]) -> Vec<String> {
    let fields = stdout
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    let mut paths = Vec::new();
    let mut index = 0;
    while let Some(field) = fields.get(index) {
        index += if matches!(field.first(), Some(b'R' | b'C')) {
            2
        } else {
            1
        };
        paths.push(String::from_utf8_lossy(field.get(3..).unwrap_or_default()).into_owned());
    }
    paths
}

/// One `--instance <alias>=<game>/<server>`: the alias before the first `=`, the game and the
/// server around the `/` after it.
fn binding(value: &str) -> CliOutcome<(String, String, String)> {
    let parsed = value.split_once('=').and_then(|(alias, place)| {
        let (game, server) = place.split_once('/')?;
        (!alias.is_empty() && !game.is_empty() && !server.is_empty() && !server.contains('/'))
            .then(|| (alias.to_owned(), game.to_owned(), server.to_owned()))
    });
    parsed.ok_or_else(|| {
        CliError::usage(format!(
            "--instance {value}: expected <alias>=<game>/<server>"
        ))
    })
}

// Workflow #373 NAV-T (exec key 80), test row NT-3. Its game root is also the fixture of the
// consumer command lines of Workflow #434 LAB-2 fix 1 (`gate_434_lab2`).
#[cfg(test)]
#[path = "tests/gate_373_navt.rs"]
pub(crate) mod gate_373_navt;
