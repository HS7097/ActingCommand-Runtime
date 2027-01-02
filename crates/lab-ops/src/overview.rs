// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl overview` (Workflow #389 MCP-8; MCP-0 command table v1.1 §4.9), the CLI original
//! of MCP `ac_overview`, and the read both share. An overview is a composite read (#389 R5) of
//! named steps: Status (the daemon, the global pause and the instances), MonitorStatus (each
//! row's monitor), RuntimeFactSnapshot (each row's `foreground`, Workflow #389 MCP-5b) and, per
//! instance, its newest run of the last 24 h (QueryEvents); none of them records anything in the
//! ledger (§2.5). `--instance` (alias, instance_id or ADB port) narrows
//! the rows to one; `--sections` answers only the blocks it names, and the reads only those
//! blocks need are skipped; `daemon` and `incomplete` are always answered. The install block and
//! the Lab tool are found from the program root and the install root as mcp-serve finds them
//! (command table D5).
//!
//! Workflow #389 MCP-9a (command table §4.10) adds three blocks: `catalog`, the active policy
//! catalog generation from the program fact `config.catalog` (null while none is active);
//! `config_generation`, the generation the Runtime runs where its `config.selection` names one
//! (since 0.12.200 no install root selects one: the block of a single-location root stays empty),
//! with `package_binding_unreadable` for each binding of the root's configuration that is
//! missing or unreadable (MCP-11's read); `watchdog`, `actingctl watchdog status` read locally
//! (null without an install root).
//!
//! stdout is one line, the same JSON as the `ac_overview` result, with every block whole, and
//! the warnings as a top-level `warnings` member (D3). Only a caller that passes a budget has
//! blocks cut (`<block>_truncated`, §2.2; Workflow #434 LAB-5D: [`within_budget`], whose order is
//! here, and MCP passes its output budget); the CLI passes none.
//!
//! Workflow #378 A5: the line also carries `outcome`: `runtime_overview_reported`, or the failure
//! alone.
//!
//! Workflow #385 P-m: the block `performance` is the shadow measurement's status
//! (`PerformanceStatus`, PERF §4.6), the object `actingctl perf-status` prints; `--instance`
//! narrows its rows as it narrows the instance rows.
//!
//! Workflow #384 D2-S5: the block `fact_refresh` is what the scheduler's fact refresh waits for
//! (`FactRefreshStatus`, D2 model §6 S5): one row per instance with a waiting key, the object
//! `actingctl fact-refresh` prints; `--instance` narrows its rows to the one instance.
//!
//! Workflow #390 九处-1 (board #390 comment 6095942731, item 1; corrected ruling 4): each
//! instance row carries `emulator_state`, the status' reading of whether the instance's emulator
//! runs (`on`, `off` or `unknown`, with the reading's `observed_at_unix_ms`), as `actingctl
//! status` shows it.
//!
//! #411 A7 (v0.12.1, register §1.98 A7-1): each instance row also carries `backend_selfcheck`,
//! the last self-check of each backend entry, read from the program facts
//! `backend.selfcheck.<entry>.status` and `.checked_at_unix_ms` in the RuntimeFactSnapshot the
//! block already reads; `emulator_state` is the emulator's running state only, not its health.
//!
//! Workflow #386 SR-6b, MCP-19b (register §1.144 M19B-3; scheduling model §8.2 item 4): each
//! instance row whose instance the latest policy evaluation decided for carries `not_running`,
//! that instance's not-running row as `actingctl schedule` prints it, from one
//! ScheduleExplanation read without candidates (it records nothing); never cut by MCP.
//!
//! #422 OV-24K (v0.12.20): the `performance` block writes each distinct dwell object once
//! (`performance_answer`); `performance` and `fact_refresh` are not read once the call budget is
//! spent (`<block>_incomplete`, `call_budget_exhausted`), as a run is not; and
//! `config_generation_mismatch` warns when the root's configuration file's sha256 is not
//! the one actingd runs (`config.selection`).
//!
//! Workflow #429 R-0b2 (register §1.243): each instance row carries `activity`, what the instance
//! does now, the member of the block's one Status read; no other read gives it, and MCP never
//! cuts it.
//!
//! Workflow #432 AGT-1b (register §1.246): the block `agent_wake` is the delivery of the Runtime's
//! messages to registered channels, the status member of the one Status read; absent with no
//! `agent_wake` section, and MCP never cuts it. Rows are read with `facts`, key `host.agent_wake`.
//!
//! Workflow #511 HOSTDESK-1 (0.12.114): the block `emulator_host` is where the emulator host
//! program runs, the status member of the one Status read, which the Runtime read for that
//! answer; absent where its provider has no emulator host to read, and MCP never cuts it.
//! HOSTDESK-2: `{observed_at_unix_ms, placement, next_start, background_desktop, mismatch?}`,
//! passed through as the Runtime answers it; FGBG-1 (`runtime-client` 25): and `pending_move?`,
//! which the read asks (`Status.with_pending_move`) only of a Runtime whose manifest in the program
//! root declares `runtime-client` 25 or later, as Workflow #392 asks `DisplayRuleView`.
//!
//! #479 TPL-ALLOW (0.12.116): an instance row carries `template_allowance_milli`, the instance's
//! template allowance in thousandths, from the configuration's facts (the instance's own
//! `config.parameters.instance.<instance id>` since Workflow #515 INSTANCE-FACTS), where its
//! configuration sets one; a row without it is an instance without one.
//!
//! Since 0.12.205: the row of an Android handset carries `device`, `{kind: "handset", system:
//! "android", bound}`, as an iOS handset's does since Workflow #479 F-2: `bound` is whether a phone is
//! bound to it. It is read by a second Status that asks the bindings (`runtime-client` 50), only of a
//! Runtime whose manifest declares that revision or later, and not for what a process the console
//! started prints.
//!
//! Since 0.12.197: the block `adb_gate` is how the adb gate stands that the Runtime keeps, from the
//! program fact `provider.adb_gate`: the fact's first row as the Runtime recorded it
//! (`contracts/runtime-fact-store.md`), with the rows behind it, who was refused last, as `refused` and
//! the time it was recorded (`observed_at_unix_ms`). Absent where the Runtime keeps no gate, which is
//! while the adb server is on adb's own port. MCP cuts `refused` before anything else and never the
//! rest. The gate's own answer, asked now, is the `watchdog` block's `adb_gate`.
//!
//! Since 0.12.205 (#285 S12): the block `storage` is how much the Runtime stores and how long the disk
//! lasts, from the program fact `host.storage`: the fact's first row as the Runtime recorded it
//! (`contracts/runtime-fact-store.md`) with the time of that reading (`observed_at_unix_ms`). Nothing is
//! measured for an answer, however much there is. `archive_bytes` and `migration_peak_bytes` are `null`:
//! the two numbers a later release fills. Absent until the Runtime made its first reading, and MCP never
//! cuts it.
//!
//! Workflow #526 standby read (since 0.12.205; `runtime-client` 53; `contracts/runtime-config.md`,
//! "Reading the standby state"): each instance row carries `standby`, whether the idle instance rests
//! and on what, a standby package set aside, the next work and the member its device is told to rest
//! on: the member of the block's one Status read, which asks it (`Status.with_standby`) only of a
//! Runtime whose manifest in the program root declares `runtime-client` 53 or later. MCP cuts it
//! first of the row blocks. A status that could not read them in time says why in place of every row's
//! member: the answer's `standby_unread`, the status member verbatim, with `incomplete`.

use crate::budget::Budget;
use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem, InstallLocation};
use crate::front::Connection;
use crate::initiator::Initiator;
use crate::instance_selector::{self, SelectorMiss};
use crate::locate;
use crate::scheduling::PAUSE_OWNER_EPOCH;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{Detail, IoOp, Outcome, RawSource};
use actingcommand_contract::{
    ADB_GATE_FACT_KEY, APPLICATION_FOREGROUND_FACT_KEY, CONFIG_CATALOG_FACT_KEY,
    CONFIG_SELECTION_FACT_KEY, ConfigCatalog, DeviceSystem, FactScalar, FactValue, InstanceId,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeFactRefreshStatus, RuntimeFactScope,
    RuntimeFactSnapshot, RuntimeInstanceStatus, RuntimeMonitorInstanceStatus,
    RuntimePerformanceStatus, RuntimeScheduleExplanation, STORAGE_FACT_KEY,
};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::convert::identity;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: actinglab status [<instance>] [--sections <block>[,<block>...]]\nblocks: global_pause, instances, run_window, lab_tool, install, performance, catalog, config_generation, watchdog, fact_refresh, agent_wake, emulator_host, adb_gate, storage (default all); daemon and incomplete are always answered";
/// The run window: the last 24 h.
const RUN_WINDOW_MS: u64 = 24 * 60 * 60 * 1000;
/// `<root>\runtime\BUILD-MANIFEST.json` is read whole up to this size.
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
/// How long the CLI reads: MCP's 25 s call budget, so that both sides end a long read alike.
const CLI_READ_BUDGET: Duration = Duration::from_secs(25);
/// Time kept back from the read's deadline before another run read starts.
const READ_RESERVE: Duration = Duration::from_secs(1);
/// #422 OV-24K: the selected configuration file is read whole up to this size for its sha256,
/// the size actingd reads its configuration up to.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
/// An instance row's not-running row (Workflow #386 SR-6b, MCP-19b).
const NOT_RUNNING: &str = "not_running";
/// A handset's row: that it is one, its device system and whether a phone is bound to it.
const HANDSET_DEVICE: &str = "device";
/// An instance row's standby (Workflow #526 standby read).
const STANDBY: &str = "standby";
/// Why no instance row has one though the status asked for it.
const STANDBY_UNREAD: &str = "standby_unread";

/// The blocks `--sections` / `sections` names (command table §4.9). `daemon` and `incomplete`
/// are always answered and are not among them; a slice that adds a block adds its name here and
/// its place in the truncation order ([`cut_to_fit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    GlobalPause,
    Instances,
    RunWindow,
    LabTool,
    Install,
    /// Workflow #385 P-m (PERF §4.6): the shadow measurement's status, as `perf-status`
    /// prints it.
    Performance,
    // Workflow #389 MCP-9a (command table §4.10).
    Catalog,
    ConfigGeneration,
    Watchdog,
    /// Workflow #384 D2-S5 (D2 model §6 S5): what the fact refresh waits for, as
    /// `fact-refresh` prints it.
    FactRefresh,
    /// Workflow #432 AGT-1b: the delivery of the Runtime's messages, the status member.
    AgentWake,
    /// Workflow #511 HOSTDESK-1: where the emulator host program runs, the status member.
    EmulatorHost,
    /// Since 0.12.197: how the adb gate the Runtime keeps stands.
    AdbGate,
    /// Since 0.12.205 (#285 S12): how much the Runtime stores and how long the disk lasts.
    Storage,
}

impl Section {
    pub const ALL: [Self; 14] = [
        Self::GlobalPause,
        Self::Instances,
        Self::RunWindow,
        Self::LabTool,
        Self::Install,
        Self::Performance,
        Self::Catalog,
        Self::ConfigGeneration,
        Self::Watchdog,
        Self::FactRefresh,
        Self::AgentWake,
        Self::EmulatorHost,
        Self::AdbGate,
        Self::Storage,
    ];

    /// The block's member name in the answer.
    pub const fn name(self) -> &'static str {
        match self {
            Self::GlobalPause => "global_pause",
            Self::Instances => "instances",
            Self::RunWindow => "run_window",
            Self::LabTool => "lab_tool",
            Self::Install => "install",
            Self::Performance => "performance",
            Self::Catalog => "catalog",
            Self::ConfigGeneration => "config_generation",
            Self::Watchdog => "watchdog",
            Self::FactRefresh => "fact_refresh",
            Self::AgentWake => "agent_wake",
            Self::EmulatorHost => "emulator_host",
            Self::AdbGate => "adb_gate",
            Self::Storage => "storage",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::GlobalPause => 0,
            Self::Instances => 1,
            Self::RunWindow => 2,
            Self::LabTool => 3,
            Self::Install => 4,
            Self::Performance => 5,
            Self::Catalog => 6,
            Self::ConfigGeneration => 7,
            Self::Watchdog => 8,
            Self::FactRefresh => 9,
            Self::AgentWake => 10,
            Self::EmulatorHost => 11,
            Self::AdbGate => 12,
            Self::Storage => 13,
        }
    }
}

/// The blocks one overview answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sections([bool; 14]);

impl Sections {
    /// Every block: `--sections` / `sections` omitted.
    pub const ALL: Self = Self([true; 14]);

    /// The blocks `names` names, each once or more; `None` when one of them names no block.
    pub fn parse<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let mut sections = [false; 14];
        for name in names {
            let section = Section::ALL
                .into_iter()
                .find(|section| section.name() == name)?;
            sections[section.index()] = true;
        }
        Some(Self(sections))
    }

    pub const fn contains(self, section: Section) -> bool {
        self.0[section.index()]
    }
}

/// One overview, as either side parsed it.
pub struct OverviewRequest {
    /// Alias, instance_id or ADB port; without it every instance.
    pub instance: Option<String>,
    pub sections: Sections,
}

/// Where the install lives, as the side found it.
pub struct Place<'a> {
    /// The program root, whose `runtime\BUILD-MANIFEST.json` is the build: the install root.
    pub root: Option<&'a Path>,
    /// The install root that holds `tools\actinglab.exe`.
    pub install_root: Option<&'a Path>,
    pub state_root: Option<&'a Path>,
}

/// One overview: its blocks, and the warnings each side renders as its own.
pub struct Overview {
    pub result: Map<String, Value>,
    pub warnings: Vec<Warning>,
}

/// A part of the overview that could not be read, reported beside it.
pub enum Warning {
    /// `install_build_manifest_unreadable`, or `call_budget_exhausted` naming the instance
    /// (`alias`) whose run was not read.
    Outcome(Outcome),
    /// A Runtime read failed: each side renders the client's failure as it renders it elsewhere.
    Runtime(RuntimeClientError),
}

/// Why an overview was refused or failed.
pub enum Failure {
    /// A CLI flag is unknown, repeated, missing its value or malformed: the flag as given.
    Argument {
        argument: String,
        problem: ArgumentProblem,
    },
    /// The CLI's `--root` names no install this process may read: its location's condition.
    Install(Outcome),
    Selector {
        miss: SelectorMiss,
        selector: String,
    },
    Clock,
    Runtime(RuntimeClientError),
}

impl Failure {
    fn argument(argument: impl AsRef<OsStr>, problem: ArgumentProblem) -> Self {
        Self::Argument {
            argument: argument.as_ref().to_string_lossy().into_owned(),
            problem,
        }
    }

    /// The failure as an outcome (Workflow #378 A5). A CLI flag failure is
    /// `actingctl_usage_invalid` with `argument` and `argument_problem` (MCP answers
    /// `arguments_invalid` for its argument failures before any read).
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Argument { argument, problem } => {
                Outcome::new(ActingctlCode::ActingctlUsageInvalid)
                    .argument(argument.as_str())
                    .argument_problem(*problem)
            }
            Self::Install(outcome) => outcome.clone(),
            Self::Selector { miss, selector } => miss.outcome(selector),
            Self::Clock => Outcome::new(ActingctlCode::ClockUnavailable),
            Self::Runtime(error) => error.outcome(),
        }
    }
}

/// The overview `request` asks for, read with `client` until `deadline`. `client` is the
/// Runtime connection, or the `{class, outcome}` the side renders when actingd does not answer:
/// then `daemon` is `{online: false, error}` and there is no `instances` member at all, since no
/// answer is not an empty system (nor a `catalog`; `config_generation` is then empty). `envelope`
/// writes an outcome inside a block (the watchdog's) as the side writes one.
///
/// Since 0.12.205 the watchdog's block is read after every read of the Runtime: it asks Task
/// Scheduler through a PowerShell, which may take tens of seconds, and none of them is `deadline`'s,
/// which bounds the reads of the Runtime.
pub fn read(
    client: Result<&RuntimeClient, Value>,
    request: &OverviewRequest,
    place: &Place<'_>,
    deadline: Instant,
    envelope: &dyn Fn(&Outcome) -> Value,
) -> Result<Overview, Failure> {
    read_with(client, request, place, deadline, &|| {
        watchdog_block(place, envelope)
    })
}

/// [`read`], its watchdog block read by `watchdog`.
fn read_with(
    client: Result<&RuntimeClient, Value>,
    request: &OverviewRequest,
    place: &Place<'_>,
    deadline: Instant,
    watchdog: &dyn Fn() -> Value,
) -> Result<Overview, Failure> {
    let sections = request.sections;
    let mut warnings = Vec::new();
    // The install block first: its warning comes before any Runtime one.
    let install = sections
        .contains(Section::Install)
        .then(|| install_view(place, &mut warnings));
    // Workflow #389 MCP-9a: the blocks read locally, as the install block is.
    let selected = sections
        .contains(Section::ConfigGeneration)
        .then(|| selected_config(place, &mut warnings))
        .flatten();
    let lab_tool = sections.contains(Section::LabTool).then(|| {
        let present = place
            .install_root
            .is_some_and(|root| root.join("tools").join("actinglab.exe").is_file());
        json!({"present": present})
    });
    let mut result = Map::new();
    let client = match client {
        Ok(client) => client,
        Err(error) => {
            result.insert(
                "daemon".to_owned(),
                json!({"online": false, "error": error}),
            );
            insert(&mut result, Section::LabTool, lab_tool);
            insert(&mut result, Section::Install, install);
            insert(
                &mut result,
                Section::ConfigGeneration,
                sections
                    .contains(Section::ConfigGeneration)
                    .then(|| config_generation_block(None, selected.as_ref(), &mut warnings)),
            );
            insert(
                &mut result,
                Section::Watchdog,
                sections.contains(Section::Watchdog).then(watchdog),
            );
            return Ok(Overview { result, warnings });
        }
    };
    let asked = status_asks(
        sections,
        FOR_THE_CONSOLE.get().is_some(),
        place,
        &mut warnings,
    );
    let status = if asked.standby {
        client.status_with_standby(asked.pending_move, false)
    } else if asked.pending_move {
        client.status_with_pending_move()
    } else {
        client.status()
    }
    .map_err(Failure::Runtime)?;
    let selected_alias = match &request.instance {
        Some(selector) => Some(
            instance_selector::select(status.instances(), selector)
                .map_err(|miss| Failure::Selector {
                    miss,
                    selector: selector.clone(),
                })?
                .instance_alias(),
        ),
        None => None,
    };
    // #411 A42: the window's end is kept beside its start, for a row with no run in it.
    let (window, window_end) =
        if sections.contains(Section::Instances) || sections.contains(Section::RunWindow) {
            let now = now_unix_ms()?;
            (Some(now.saturating_sub(RUN_WINDOW_MS)), now)
        } else {
            (None, 0)
        };
    let mut incomplete = false;
    // The program facts (Workflow #389 MCP-5b, MCP-9a): read once when a block needs them;
    // RuntimeFactSnapshot records nothing. FACT-PREFIX: only the keys the blocks read
    // (`overview_fact_prefixes`), kept by a Runtime whose manifest declares it.
    let facts = if [
        Section::Instances,
        Section::Catalog,
        Section::ConfigGeneration,
        Section::AdbGate,
        Section::Storage,
    ]
    .into_iter()
    .any(|section| sections.contains(section))
    {
        match crate::runtime_facts::read(client, &overview_fact_prefixes(), place.root) {
            Ok(read) => Some(read.snapshot),
            Err(error) => {
                warnings.push(Warning::Runtime(error));
                incomplete = true;
                None
            }
        }
    } else {
        None
    };
    let mut instances = window
        .filter(|_| sections.contains(Section::Instances))
        .map(|window| {
            instance_rows(
                client,
                &status,
                selected_alias,
                RunWindow {
                    since_unix_ms: window,
                    until_unix_ms: window_end,
                },
                deadline,
                facts.as_ref(),
                &mut warnings,
                &mut incomplete,
            )
        });
    // Workflow #386 SR-6b, MCP-19b (register §1.144 M19B-3): each row's not-running row, from one
    // ScheduleExplanation read without candidates, of the selected instance or of every one.
    // #422 OV-24K fix 1 (L3): a read the call budget left no time to start is not started.
    if let Some(rows) = instances.as_mut() {
        if budget_spent(deadline) {
            not_running_skipped(rows, &mut warnings);
            incomplete = true;
        } else {
            not_running_rows(
                rows,
                client.schedule_explanation(selected_alias, false),
                &mut warnings,
                &mut incomplete,
            );
        }
    }
    result.insert(
        "daemon".to_owned(),
        json!({"online": true, "owner_epoch": status.owner_epoch()}),
    );
    if let Some(pause) = status
        .scheduling_pause()
        .filter(|_| sections.contains(Section::GlobalPause))
    {
        let mut block = json!(pause);
        name_owner_epoch(&mut block, &status);
        result.insert(Section::GlobalPause.name().to_owned(), block);
    }
    // Workflow #432 AGT-1b: from the one Status read above; no other read gives it.
    if let Some(agent_wake) = status
        .agent_wake()
        .filter(|_| sections.contains(Section::AgentWake))
    {
        result.insert(Section::AgentWake.name().to_owned(), json!(agent_wake));
    }
    // Workflow #511 HOSTDESK-1: from the one Status read above, which read it for this answer.
    if let Some(emulator_host) = status
        .emulator_host()
        .filter(|_| sections.contains(Section::EmulatorHost))
    {
        result.insert(
            Section::EmulatorHost.name().to_owned(),
            json!(emulator_host),
        );
    }
    insert(&mut result, Section::Instances, instances);
    incomplete |= standby_unread(&status, &mut result);
    insert(
        &mut result,
        Section::RunWindow,
        window
            .filter(|_| sections.contains(Section::RunWindow))
            .map(|window| json!({"since_unix_ms": window})),
    );
    insert(&mut result, Section::LabTool, lab_tool);
    insert(&mut result, Section::Install, install);
    // Workflow #385 P-m (PERF §4.6): the shadow measurement's status; a read that fails
    // leaves a warning and no block, never an empty one. #422 OV-24K: a read the call budget
    // left no time to start is not started.
    if sections.contains(Section::Performance) {
        if budget_spent(deadline) {
            budget_skipped(&mut result, Section::Performance, &mut warnings);
            incomplete = true;
        } else {
            match performance_block(client, selected_alias) {
                Ok(status) => {
                    result.insert(
                        Section::Performance.name().to_owned(),
                        performance_answer(&status),
                    );
                }
                Err(error) => {
                    warnings.push(Warning::Runtime(error));
                    incomplete = true;
                }
            }
        }
    }
    // Workflow #389 MCP-9a (command table §4.10).
    if sections.contains(Section::Catalog)
        && let Some(facts) = &facts
    {
        match catalog_block(facts) {
            Ok(block) => insert(&mut result, Section::Catalog, Some(block)),
            Err(outcome) => {
                warnings.push(Warning::Outcome(outcome));
                incomplete = true;
            }
        }
    }
    insert(
        &mut result,
        Section::ConfigGeneration,
        sections
            .contains(Section::ConfigGeneration)
            .then(|| config_generation_block(facts.as_ref(), selected.as_ref(), &mut warnings)),
    );
    // Its place among the blocks; it is read below, once the Runtime is asked nothing more.
    insert(
        &mut result,
        Section::Watchdog,
        sections.contains(Section::Watchdog).then_some(Value::Null),
    );
    insert(
        &mut result,
        Section::AdbGate,
        facts
            .as_ref()
            .filter(|_| sections.contains(Section::AdbGate))
            .and_then(adb_gate_block),
    );
    insert(
        &mut result,
        Section::Storage,
        facts
            .as_ref()
            .filter(|_| sections.contains(Section::Storage))
            .and_then(storage_block),
    );
    // Workflow #384 D2-S5 (D2 model §6 S5): what the fact refresh waits for; a read that fails
    // leaves a warning and no block, never an empty one. #422 OV-24K: a read the call budget
    // left no time to start is not started.
    if sections.contains(Section::FactRefresh) {
        if budget_spent(deadline) {
            budget_skipped(&mut result, Section::FactRefresh, &mut warnings);
            incomplete = true;
        } else {
            match fact_refresh_block(client, selected_alias) {
                Ok(status) => {
                    result.insert(Section::FactRefresh.name().to_owned(), json!(status));
                }
                Err(error) => {
                    warnings.push(Warning::Runtime(error));
                    incomplete = true;
                }
            }
        }
    }
    // Since 0.12.205: whether an Android handset has a phone, which the Runtime records as no fact and
    // answers a second Status that asks it, from `runtime-client` 50 on. The last read, so that a Runtime
    // that refuses it costs no other block; not asked for what a process the console started prints.
    // Here the status's own asks read the manifest already wherever the rows or the emulator host were
    // asked for (`status_asks`), and said so if it could not be read.
    let said = sections.contains(Section::Install)
        || sections.contains(Section::EmulatorHost)
        || sections.contains(Section::Instances);
    if let Some(rows) = result.get_mut(Section::Instances.name())
        && FOR_THE_CONSOLE.get().is_none()
        && runtime_declares(place, HANDSET_BINDINGS_REVISION, said, &mut warnings)
    {
        if budget_spent(deadline) {
            warnings.push(Warning::Outcome(
                Outcome::new(ActingctlCode::CallBudgetExhausted).member(HANDSET_DEVICE),
            ));
            incomplete = true;
        } else {
            android_handset_rows(
                rows,
                client.status_with_handset_bindings(),
                &mut warnings,
                &mut incomplete,
            );
        }
    }
    insert(
        &mut result,
        Section::Watchdog,
        sections.contains(Section::Watchdog).then(watchdog),
    );
    if incomplete {
        result.insert("incomplete".to_owned(), json!(true));
    }
    Ok(Overview { result, warnings })
}

/// The install root's configuration file as it is now.
struct Selected {
    config: PathBuf,
    /// #422 OV-24K: the configuration file's `sha256:<hex>`, as actingd names the file it read
    /// in `config.selection`; `None` when the file could not be read.
    config_sha256: Option<String>,
}

/// The install root's configuration, read as `actingctl packs` reads it (Workflow #389 MCP-11), and
/// one `package_binding_unreadable` warning
/// per binding of that configuration whose path is missing or cannot be read (command table
/// §4.10; M-PKG §5.5: no package content is pinned, only the bound paths are checked). Without
/// an install root there is nothing to read; a configuration that cannot be read is
/// its refusal, as a warning. #422 OV-24K: the configuration file's bytes are read once more for
/// their sha256; a file that cannot be read for it is a warning too, unless the packs read
/// already warned about the configuration.
fn selected_config(place: &Place<'_>, warnings: &mut Vec<Warning>) -> Option<Selected> {
    let root = place.install_root?;
    let config = match crate::packs::selected_config(Some(root)) {
        Ok(config) => config,
        Err(error) => {
            warnings.push(Warning::Outcome(error.outcome()));
            return None;
        }
    };
    let packs_warned = match crate::packs::read(&config, &crate::packs::Query::default()) {
        Ok(answer) => {
            warnings.extend(
                answer
                    .warnings()
                    .iter()
                    .filter(|warning| warning.is(ActingctlCode::PackageBindingUnreadable))
                    .cloned()
                    .map(Warning::Outcome),
            );
            false
        }
        Err(error) => {
            warnings.push(Warning::Outcome(error.outcome()));
            true
        }
    };
    let config_sha256 = match read_bounded(&config, MAX_CONFIG_BYTES) {
        Ok(bytes) => Some(actingcommand_runtime_config::sha256_text(&bytes)),
        Err(outcome) => {
            if !packs_warned {
                warnings.push(Warning::Outcome(outcome));
            }
            None
        }
    };
    Some(Selected {
        config,
        config_sha256,
    })
}

/// `{running?}`: the configuration generation the Runtime's `config.selection` names, which a Runtime
/// started from an A/B installation recorded and no Runtime of a single-location root does, so there
/// the block is empty. The install root selects no generation since 0.12.200, so `selected`, which a
/// single-location root's block never had, is given nowhere. #422 OV-24K: when the root's
/// configuration file's sha256 is not the `config_sha256` of `config.selection`, the file actingd
/// read at its start, the warning `config_generation_mismatch` names the file (`path`): an edit
/// actingd has not loaded, for which a restart is needed.
fn config_generation_block(
    facts: Option<&RuntimeFactSnapshot>,
    selected: Option<&Selected>,
    warnings: &mut Vec<Warning>,
) -> Value {
    let running = facts.and_then(|facts| running_selection(facts, "config_generation"));
    let running_config = facts.and_then(|facts| running_selection(facts, "config_sha256"));
    let mut block = Map::new();
    if let Some(running) = running.and_then(|generation| generation.parse::<u64>().ok()) {
        block.insert("running".to_owned(), json!(running));
    }
    if let Some(selected) = selected
        && let (Some(running), Some(file)) = (running_config, selected.config_sha256.as_deref())
        && file != running
    {
        warnings.push(Warning::Outcome(
            Outcome::new(ActingctlCode::ConfigGenerationMismatch).path(&selected.config),
        ));
    }
    Value::Object(block)
}

/// The text member `member` of the Runtime's `config.selection` row (`config_generation` in
/// decimal text, `config_sha256`), when it records one.
pub(crate) fn running_selection<'f>(
    facts: &'f RuntimeFactSnapshot,
    member: &str,
) -> Option<&'f str> {
    let record = facts.records.iter().find(|record| {
        record.scope == RuntimeFactScope::Runtime && record.key == CONFIG_SELECTION_FACT_KEY
    })?;
    let FactValue::RecordList(rows) = &record.value else {
        return None;
    };
    match rows.first()?.get(member)? {
        FactScalar::String(text) => Some(text.as_str()),
        _ => None,
    }
}

/// The active policy catalog generation, `config.catalog` (register A5): `{catalog_id,
/// catalog_version, catalog_hash, activated_event_id, approval_id?, approval_disposition?,
/// previous_catalog_id?, previous_catalog_version?}`, or null while none is active. A record
/// that does not read back is its refusal (`invalid_fact_snapshot_record`).
///
/// #428 CW-1 (register §1.290): when the active composed generation compiled with warnings
/// (`config.catalog_warnings`), the block also carries [`CATALOG_COMPILE_WARNINGS`]
/// `{count, codes, items}`: how many warnings, their codes, and each warning's place
/// `{warning, game?, pointer}` (its code, its game and its JSON pointer in that game's
/// `schedule.json`), as many as the fact holds. Fix 1: when the fact's 256 rows left some out, it
/// also carries `items_omitted` and `counts_omitted`, how many place rows and count rows are
/// missing (a warning whose count row is missing is in neither `count` nor `codes`). Without
/// warnings the block is as before.
///
/// #428 SCHED-C1b (register §1.299): when the active composed generation holds fixed values or
/// declared valuations (`config.catalog_provenance`), the block also carries
/// [`CATALOG_BENEFIT_PROVENANCE`] `{fixed_value {pack, model}, valuation {pack, model}, items}`
/// ([`benefit_provenance`]). Without them, and on a state root without the fact, the block is as
/// before.
fn catalog_block(facts: &RuntimeFactSnapshot) -> Result<Value, Outcome> {
    let Some(record) = facts.records.iter().find(|record| {
        record.scope == RuntimeFactScope::Runtime && record.key == CONFIG_CATALOG_FACT_KEY
    }) else {
        return Ok(Value::Null);
    };
    let mut block = ConfigCatalog::from_fact_record(record)
        .map(|catalog| json!(catalog))
        .map_err(|error| Outcome::new(error.code()))?;
    if let Some(warnings) = compile_warnings(facts)?
        && let Value::Object(members) = &mut block
    {
        members.insert(CATALOG_COMPILE_WARNINGS.to_owned(), warnings);
    }
    if let Some(provenance) = benefit_provenance(facts)?
        && let Value::Object(members) = &mut block
    {
        members.insert(CATALOG_BENEFIT_PROVENANCE.to_owned(), provenance);
    }
    Ok(block)
}

/// #428 CW-1: the member of the `catalog` block that carries the active composed generation's
/// compile warnings; MCP cuts its `items` before the block ([`catalog_block`]).
pub const CATALOG_COMPILE_WARNINGS: &str = "compile_warnings";

/// #428 CW-1: `{count, codes, items, items_omitted?, counts_omitted?}` of
/// `config.catalog_warnings`, `None` without the fact or with no warning in it. A record that does not read back is its refusal
/// (`invalid_fact_snapshot_record`).
fn compile_warnings(facts: &RuntimeFactSnapshot) -> Result<Option<Value>, Outcome> {
    let Some(record) = facts.records.iter().find(|record| {
        record.scope == RuntimeFactScope::Runtime
            && record.key == actingcommand_contract::CONFIG_CATALOG_WARNINGS_FACT_KEY
    }) else {
        return Ok(None);
    };
    let warnings = actingcommand_contract::ConfigCatalogWarnings::from_fact_record(record)
        .map_err(|error| Outcome::new(error.code()))?;
    if warnings.is_empty() {
        return Ok(None);
    }
    let mut codes = warnings
        .counts
        .iter()
        .map(|count| count.warning.as_str())
        .collect::<Vec<_>>();
    codes.sort_unstable();
    codes.dedup();
    let items = warnings
        .places
        .iter()
        .map(|place| {
            let mut item = Map::new();
            item.insert("warning".to_owned(), json!(place.warning));
            if let Some(game) = &place.game {
                item.insert("game".to_owned(), json!(game));
            }
            item.insert("pointer".to_owned(), json!(place.pointer));
            Value::Object(item)
        })
        .collect::<Vec<_>>();
    let mut block = json!({
        "count": warnings.total(),
        "codes": codes,
        "items": items,
    });
    // Fix 1 (Fail Loud): the fact's row bound left rows out; the block says how many of each.
    if warnings.is_cut() {
        block["items_omitted"] = json!(warnings.places_omitted);
        block["counts_omitted"] = json!(warnings.counts_omitted);
    }
    Ok(Some(block))
}

/// #428 SCHED-C1b: the member of the `catalog` block that says who wrote the active composed
/// generation's values; MCP cuts its `items` before the block, ahead of the compile warnings'
/// ([`catalog_block`]).
pub const CATALOG_BENEFIT_PROVENANCE: &str = "benefit_provenance";

/// #428 SCHED-C1b (register §1.299; `contracts/standard-pack-schedule.md`, "Provenance"):
/// `{fixed_value {pack, model}, valuation {pack, model}, items, items_omitted?, counts_omitted?}`
/// of `config.catalog_provenance`: how many fixed values and declared valuations every game's
/// file holds by the pack's hand and by the model's export, then each one as
/// `{game, kind, origin, id}`; when the fact's 256 rows left some out, `items_omitted` and
/// `counts_omitted`, how many id rows and count rows are missing (a value whose count row is
/// missing is in no count). `None` without the fact or with nothing in it, as
/// [`compile_warnings`]. A record that does not read back is its refusal
/// (`invalid_fact_snapshot_record`).
fn benefit_provenance(facts: &RuntimeFactSnapshot) -> Result<Option<Value>, Outcome> {
    let Some(record) = facts.records.iter().find(|record| {
        record.scope == RuntimeFactScope::Runtime
            && record.key == actingcommand_contract::CONFIG_CATALOG_PROVENANCE_FACT_KEY
    }) else {
        return Ok(None);
    };
    let provenance = actingcommand_contract::ConfigCatalogProvenance::from_fact_record(record)
        .map_err(|error| Outcome::new(error.code()))?;
    if provenance.is_empty() {
        return Ok(None);
    }
    let mut block = Map::new();
    for kind in actingcommand_contract::CatalogValueKind::ALL {
        let mut origins = Map::new();
        for origin in actingcommand_contract::CatalogValueOrigin::ALL {
            let total = provenance.total(kind, origin);
            origins.insert(origin.as_str().to_owned(), json!(total));
        }
        block.insert(kind.as_str().to_owned(), Value::Object(origins));
    }
    let items = provenance
        .ids
        .iter()
        .map(|entry| {
            let mut item = Map::new();
            item.insert("game".to_owned(), json!(entry.game));
            item.insert("kind".to_owned(), json!(entry.kind.as_str()));
            item.insert("origin".to_owned(), json!(entry.origin.as_str()));
            item.insert("id".to_owned(), json!(entry.id));
            Value::Object(item)
        })
        .collect::<Vec<_>>();
    block.insert("items".to_owned(), Value::Array(items));
    let mut block = Value::Object(block);
    // As CW-1 fix 1 (Fail Loud): the fact's row bound left rows out; the block says how many.
    if provenance.is_cut() {
        block["items_omitted"] = json!(provenance.ids_omitted);
        block["counts_omitted"] = json!(provenance.counts_omitted);
    }
    Ok(Some(block))
}

/// `actingctl watchdog status` of the install root, read locally (command table §4.10): its
/// `decision`, `attention`, `starts_24h` and `last_tick`; null without an install root. Workflow
/// #434 LAB-6S2-B1: its probe of the Runtime declares the word of the program in force
/// (`crate::front::current`); since LAB-6S2-B2 `Lab-CLI` for actingctl's and `Lab-MCP` for
/// today's MCP server's, which says it is the MCP front.
fn watchdog_block(place: &Place<'_>, envelope: &dyn Fn(&Outcome) -> Value) -> Value {
    match (place.install_root, WATCHDOG_BLOCK.get()) {
        (Some(root), Some(block)) => block(root, crate::front::current().initiator(), envelope),
        _ => Value::Null,
    }
}

/// The member of the block `adb_gate` that names who was refused last.
const ADB_GATE_REFUSED: &str = "refused";

/// How the adb gate stands that the Runtime keeps: the first row of `provider.adb_gate`, as it was
/// recorded, with when that was and, for a gate that answers, who was refused last, the rows behind it.
/// `None` without the fact, and with an empty one, which a Runtime that keeps no gate records in place of
/// an earlier one's.
fn adb_gate_block(facts: &RuntimeFactSnapshot) -> Option<Value> {
    let record = facts.records.iter().find(|record| {
        record.scope == RuntimeFactScope::Runtime && record.key == ADB_GATE_FACT_KEY
    })?;
    let FactValue::RecordList(rows) = &record.value else {
        return None;
    };
    let mut rows = rows.iter().map(plain_row);
    let mut block = rows.next()?;
    if block.get("answers") == Some(&json!(true)) {
        block.insert(
            ADB_GATE_REFUSED.to_owned(),
            Value::Array(rows.map(Value::Object).collect()),
        );
    }
    block.insert(
        "observed_at_unix_ms".to_owned(),
        json!(record.observed_at_unix_ms),
    );
    Some(Value::Object(block))
}

/// One row of a record list as an object, each value in its plain form.
fn plain_row(row: &BTreeMap<String, FactScalar>) -> Map<String, Value> {
    let plain = |value: &FactScalar| match value {
        FactScalar::Boolean(value) => json!(value),
        FactScalar::Integer(value) => json!(value),
        FactScalar::String(value) => json!(value),
        FactScalar::TimestampMs(value) | FactScalar::DurationMs(value) => json!(value),
    };
    row.iter()
        .map(|(member, value)| (member.clone(), plain(value)))
        .collect()
}

/// The numbers of the block `storage` that no build records yet, answered as `null`: how large what was
/// taken out of the database is, and how much room taking it out needs at most.
const STORAGE_LATER: [&str; 2] = ["archive_bytes", "migration_peak_bytes"];

/// Since 0.12.205 (#285 S12): how much the Runtime stores and how long the disk lasts, the first row of
/// `host.storage` with the time of that reading; the earlier readings behind it are for the Runtime's
/// own use. `None` without the fact: a Runtime that made no reading yet, or one before it had the
/// watch.
fn storage_block(facts: &RuntimeFactSnapshot) -> Option<Value> {
    let record = facts.records.iter().find(|record| {
        record.scope == RuntimeFactScope::Runtime && record.key == STORAGE_FACT_KEY
    })?;
    let FactValue::RecordList(rows) = &record.value else {
        return None;
    };
    let mut block = plain_row(rows.first()?);
    for member in STORAGE_LATER {
        block.entry(member).or_insert(Value::Null);
    }
    block.insert(
        "observed_at_unix_ms".to_owned(),
        json!(record.observed_at_unix_ms),
    );
    Some(Value::Object(block))
}

/// Workflow #434 LAB-1: the reader of the `watchdog` block, `actingctl watchdog status` of an
/// install root written with `envelope`. Since LAB-4 the watchdog is `crates/watchdog`, which
/// reads actingctl's codes from this crate and so cannot be linked by it: the program hands the
/// crate's reader (`overview_block`) over at its start ([`set_watchdog_block`]); on Windows only,
/// where the watchdog runs, as before. Workflow #434 LAB-6S2-B1: with the word its probe of the
/// Runtime declares (`None`: the CLI channel without a word, as on 0.12.58).
pub type WatchdogBlock = fn(&Path, Option<Initiator>, &dyn Fn(&Outcome) -> Value) -> Value;

static WATCHDOG_BLOCK: OnceLock<WatchdogBlock> = OnceLock::new();

/// Hands the `watchdog` block's reader to this process's overview, once, before the first
/// overview; `false` when one was handed over already (that one stays). Without one the block is
/// null, as on a platform without the watchdog.
pub fn set_watchdog_block(block: WatchdogBlock) -> bool {
    WATCHDOG_BLOCK.set(block).is_ok()
}

/// PAUSE-EXPIRY fix round 2 (the review's G3; `contracts/scheduling-pause.md`, "Status"): set
/// once by a Lab process the console started (`--via ui`), whose printed status a console of
/// `runtime-client` 27 or lower may read: its instance rows then leave a pause's deadline
/// (`expires_at_unix_ms`) out, though the Runtime answers it to the process's connections; since
/// 0.12.186 its pauses leave their `owner_epoch` out too ([`name_owner_epoch`]).
static FOR_THE_CONSOLE: OnceLock<()> = OnceLock::new();

/// Says, once, that this process prints its status for the console (`FOR_THE_CONSOLE`).
pub fn print_for_the_console() {
    let _ = FOR_THE_CONSOLE.set(());
}

/// Workflow #385 P-m (PERF §4.6): the shadow measurement's status (`PerformanceStatus`), its
/// rows narrowed to the instance `selected` names (an alias) when given. `perf-status` prints
/// it and `ac_overview` answers it as its `performance` block.
pub fn performance_block(
    client: &RuntimeClient,
    selected: Option<&str>,
) -> Result<RuntimePerformanceStatus, RuntimeClientError> {
    let mut status = client.performance_status()?;
    if let Some(alias) = selected {
        status.instances.retain(|row| row.instance_alias == alias);
    }
    Ok(status)
}

/// The views of each performance row, and the dwell members of each view.
const PERFORMANCE_VIEWS: [&str; 2] = ["learning_view", "normal_view"];
const PERFORMANCE_DWELLS: [&str; 2] = ["dwell_24h", "dwell_total"];

/// #422 OV-24K: the performance status as `perf-status` prints it and `ac_overview` answers its
/// `performance` block. It is `status` with every dwell written once: `dwell` lists each
/// distinct dwell object (`{s0_ms, …, s4_ms}`) once, in the order first met (the host row, then
/// each instance row; in a row the learning view, then the normal view; in a view 24 h, then
/// total), and each view names its own by their index there, `dwell_24h_ref` and
/// `dwell_total_ref`, in place of `dwell_24h` and `dwell_total`. Nothing is lost: a view whose
/// dwell differs from every other has an entry of its own. The rows' identical dwell was written
/// up to 24 times (host and five instances, two views, two periods).
pub fn performance_answer(status: &RuntimePerformanceStatus) -> Value {
    let mut answer = json!(status);
    let mut dwell = Vec::<Value>::new();
    let mut share = |row: &mut Value| {
        for view in PERFORMANCE_VIEWS {
            let Some(view) = row.get_mut(view).and_then(Value::as_object_mut) else {
                continue;
            };
            for member in PERFORMANCE_DWELLS {
                let Some(value) = view.remove(member) else {
                    continue;
                };
                let index = match dwell.iter().position(|seen| *seen == value) {
                    Some(index) => index,
                    None => {
                        dwell.push(value);
                        dwell.len() - 1
                    }
                };
                view.insert(format!("{member}_ref"), json!(index));
            }
        }
    };
    if let Some(host) = answer.get_mut("host") {
        share(host);
    }
    for row in answer
        .get_mut("instances")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        share(row);
    }
    if let Some(members) = answer.as_object_mut() {
        members.insert("dwell".to_owned(), Value::Array(dwell));
    }
    answer
}

/// Workflow #384 D2-S5 (D2 model §6 S5, §8 T39): what the scheduler's fact refresh waits for
/// (`FactRefreshStatus`), its rows narrowed to the instance `selected` names (an alias) when
/// given. `fact-refresh` prints it and `ac_overview` answers it as its `fact_refresh` block.
pub fn fact_refresh_block(
    client: &RuntimeClient,
    selected: Option<&str>,
) -> Result<RuntimeFactRefreshStatus, RuntimeClientError> {
    let mut status = client.fact_refresh_status()?;
    if let Some(alias) = selected {
        status.instances.retain(|row| row.instance_alias == alias);
    }
    Ok(status)
}

fn insert(result: &mut Map<String, Value>, section: Section, block: Option<Value>) {
    if let Some(block) = block {
        result.insert(section.name().to_owned(), block);
    }
}

/// Whether the call budget leaves no time to start another Runtime read: `deadline` less the
/// reserve kept back for answering has passed.
fn budget_spent(deadline: Instant) -> bool {
    Instant::now() + READ_RESERVE >= deadline
}

/// #422 OV-24K: the block `section`, whose Runtime read the call budget left no time to start,
/// as a run is (`run_block`): no block, `<block>_incomplete: true` in its place and the warning
/// `call_budget_exhausted` naming the block (`member`, fix 1, L2); the caller marks the overview
/// incomplete.
fn budget_skipped(result: &mut Map<String, Value>, section: Section, warnings: &mut Vec<Warning>) {
    result.insert(format!("{}_incomplete", section.name()), json!(true));
    warnings.push(Warning::Outcome(
        Outcome::new(ActingctlCode::CallBudgetExhausted).member(section.name()),
    ));
}

/// #422 OV-24K fix 1 (L3): the not-running rows, whose ScheduleExplanation read the call budget
/// left no time to start: no row gains `not_running`, each gains `not_running_incomplete: true`,
/// and one warning `call_budget_exhausted` names the block (`member` `not_running`); the caller
/// marks the overview incomplete.
fn not_running_skipped(rows: &mut Value, warnings: &mut Vec<Warning>) {
    for row in rows.as_array_mut().into_iter().flatten() {
        row["not_running_incomplete"] = json!(true);
    }
    warnings.push(Warning::Outcome(
        Outcome::new(ActingctlCode::CallBudgetExhausted).member(NOT_RUNNING),
    ));
}

/// Now, in Unix milliseconds.
fn now_unix_ms() -> Result<u64, Failure> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .ok_or(Failure::Clock)
}

/// One row per instance of `status` (only the `selected` one when given), each with its monitor,
/// the foreground package it last reported, its last backend self-check (#411 A7) and its newest
/// run first recorded since `window`. A
/// monitor, program fact or run read that fails leaves a warning and marks the overview
/// incomplete; a run read past the deadline is not started.
#[allow(clippy::too_many_arguments)]
fn instance_rows(
    client: &RuntimeClient,
    status: &RuntimeControlPlaneStatus,
    selected: Option<&str>,
    window: RunWindow,
    deadline: Instant,
    facts: Option<&RuntimeFactSnapshot>,
    warnings: &mut Vec<Warning>,
    incomplete: &mut bool,
) -> Value {
    let monitors = match client.monitor_status() {
        Ok(monitors) => Some(monitors),
        Err(error) => {
            warnings.push(Warning::Runtime(error));
            *incomplete = true;
            None
        }
    };
    let mut rows = Vec::new();
    for instance in status
        .instances()
        .iter()
        .filter(|instance| selected.is_none_or(|alias| instance.instance_alias() == alias))
    {
        let monitor = monitors.as_ref().and_then(|monitors| {
            monitors
                .instances()
                .iter()
                .find(|monitor| monitor.instance_alias() == instance.instance_alias())
        });
        let mut row = instance_row(instance, monitor);
        if let Some(pause) = row.get_mut("pause") {
            name_owner_epoch(pause, status);
        }
        // Workflow #389 MCP-5b (MCP-0 command table v1.1 §4.6, D10, ruling Q7).
        if let Some(foreground) = facts.and_then(|facts| foreground(facts, instance.instance_id()))
        {
            row["foreground"] = foreground;
        }
        // #411 A7: the last backend self-check, present whenever the program facts were read
        // (`{}` while no entry was checked), so "never checked" differs from "not reported".
        if let Some(facts) = facts {
            row["backend_selfcheck"] = backend_selfcheck(facts, instance.instance_id());
        }
        // Workflow #479 F-2: an iOS handset's row says it is a handset, its device system and
        // whether a phone is bound to it. Since 0.12.205 an Android handset's says the same, from
        // another read (`android_handset_rows`); every other row is as before.
        if let Some(device) = facts.and_then(|facts| handset_device(facts, instance.instance_id()))
        {
            row[HANDSET_DEVICE] = device;
        }
        // #479 TPL-ALLOW: the instance's template allowance in effect, where its configuration
        // sets one; every other row is as before (no allowance).
        if let Some(milli) =
            facts.and_then(|facts| template_allowance_milli(facts, instance.instance_id()))
        {
            row["template_allowance_milli"] = json!(milli);
        }
        run_block(
            client, instance, window, deadline, &mut row, warnings, incomplete,
        );
        rows.push(row);
    }
    Value::Array(rows)
}

/// Since 0.12.186 (`contracts/scheduling-pause.md`, "Conditional resume"; the coordinator's ruling
/// of 12-25): the pause block `pause` (`global_pause`, or an instance row's `pause`) names the
/// `owner_epoch` its `revision` counts in, which the answer gave in `daemon` alone, so that the
/// block as it stands is what `resume`'s `expect` takes (`scheduling::pause_expectation`). Left out
/// of what a process the console started prints, as a pause's deadline is (`FOR_THE_CONSOLE`): its
/// reader may refuse a member it does not know.
fn name_owner_epoch(pause: &mut Value, status: &RuntimeControlPlaneStatus) {
    if FOR_THE_CONSOLE.get().is_none()
        && let Some(members) = pause.as_object_mut()
    {
        members.insert(PAUSE_OWNER_EPOCH.to_owned(), json!(status.owner_epoch()));
    }
}

/// The run window of one overview (#411 A42): from 24 h before the read (`since_unix_ms`, the
/// `run_window` block's start) to the read (`until_unix_ms`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunWindow {
    pub since_unix_ms: u64,
    pub until_unix_ms: u64,
}

/// One instance row's run members. `run` is at most one brief run status: the instance's newest
/// run admitted in `window`, the open one when a run is open. #411 A42, #422 IDLE-OV: it is found
/// by a forward listing of the window on the instance (runtime-client `latest_runs`): its main
/// admissions and terminals, then its entry facts from its newest run on (H1). An instance
/// without a run there normally costs one page per listing type, a busy one does not read the
/// entry facts of its whole window, and the read ends by `deadline` less the reserve. A first
/// listing page whose window lookup the Runtime's read budget cut (under contention for the
/// shared connection) starts at the query's first sequence instead, sequence 1 for most, and
/// pages through the history before the window, its rows still filtered to the window.
/// When the read finished without a run, the row says so: `run_none_in_window {since_unix_ms,
/// until_unix_ms}`, the window's bounds. A read the call budget left no time to start
/// (`call_budget_exhausted` naming the instance), one the deadline stopped, and one that failed
/// (its warning) each mark the row `run_incomplete` and the overview incomplete.
pub fn run_block(
    client: &RuntimeClient,
    instance: &RuntimeInstanceStatus,
    window: RunWindow,
    deadline: Instant,
    row: &mut Value,
    warnings: &mut Vec<Warning>,
    incomplete: &mut bool,
) {
    if budget_spent(deadline) {
        // The call budget left no time to read the runs of this instance.
        *incomplete = true;
        row["run_incomplete"] = json!(true);
        warnings.push(Warning::Outcome(
            Outcome::new(ActingctlCode::CallBudgetExhausted).alias(instance.instance_alias()),
        ));
        return;
    }
    let read_until = deadline.checked_sub(READ_RESERVE).unwrap_or(deadline);
    match client.latest_runs(instance.instance_id(), window.since_unix_ms, 1, read_until) {
        Ok(latest) => {
            if let Some(run) = latest.runs.first() {
                row["run"] = json!(run);
            } else if !latest.incomplete {
                row["run_none_in_window"] = json!({
                    "since_unix_ms": window.since_unix_ms,
                    "until_unix_ms": window.until_unix_ms,
                });
            }
            if latest.incomplete {
                *incomplete = true;
                row["run_incomplete"] = json!(true);
            }
        }
        Err(error) => {
            *incomplete = true;
            row["run_incomplete"] = json!(true);
            warnings.push(Warning::Runtime(error));
        }
    }
}

pub(crate) fn instance_row(
    instance: &RuntimeInstanceStatus,
    monitor: Option<&RuntimeMonitorInstanceStatus>,
) -> Value {
    let mut row = Map::new();
    row.insert("alias".to_owned(), json!(instance.instance_alias()));
    row.insert("instance_id".to_owned(), json!(instance.instance_id()));
    if let Some(port) = instance.adb_port() {
        row.insert("adb_port".to_owned(), json!(port));
    }
    if let Some(game_id) = instance.game_id() {
        row.insert("game_id".to_owned(), json!(game_id));
    }
    row.insert("lease_active".to_owned(), json!(instance.lease_active()));
    row.insert("queued".to_owned(), json!(instance.queued_request_count()));
    if let Some(pause) = instance.pause() {
        // Data members whose names a code would take (`stage`, `*_reason`) are inserted by
        // name, outside `json!`.
        let mut members = Map::new();
        members.insert("revision".to_owned(), json!(pause.revision));
        members.insert("stage".to_owned(), json!(pause.stage));
        members.insert("pause_reason".to_owned(), json!(pause.pause_reason));
        // #480 PG-2e (register §1.485): the pause's mode and what is in its way, as the Runtime
        // answers them (since 0.12.75; each absent when the status leaves it out).
        if let Some(mode) = pause.pause_mode {
            members.insert("pause_mode".to_owned(), json!(mode));
        }
        if !pause.in_the_way.is_empty() {
            members.insert("in_the_way".to_owned(), json!(pause.in_the_way));
        }
        // PAUSE-EXPIRY (`runtime-client` 28): when the Runtime lifts the pause by itself, as it
        // answers it to a connection not bound to the console (absent for a pause without one).
        // Fix round 2 (the review's G3): left out of what a process the console started prints.
        if let Some(expires_at_unix_ms) = pause.expires_at_unix_ms
            && FOR_THE_CONSOLE.get().is_none()
        {
            members.insert("expires_at_unix_ms".to_owned(), json!(expires_at_unix_ms));
        }
        row.insert("pause".to_owned(), Value::Object(members));
    }
    // Workflow #403: an instance an unconfirmed close fenced, and whether it waits for a person;
    // #411 A38: while it waits, since when and its periodic self-check (`person_wait`). The row
    // carries the status member as the Runtime answers it.
    if let Some(fence) = instance.resource_fence() {
        row.insert("resource_fence".to_owned(), json!(fence));
    }
    // Workflow #489 AVAIL-1: an instance its device self-check made unavailable, since when, why,
    // its probes and whether a person was told; the status member as the Runtime answers it.
    if let Some(unavailable) = instance.unavailable() {
        row.insert("unavailable".to_owned(), json!(unavailable));
    }
    // Workflow #437 G1 fix round 1: a member of a device group of several whose device is held
    // for another member's unconfirmed close (`device_group_wait` `close_unconfirmed`, `alias` that
    // member), the status member as the Runtime answers it.
    if let Some(held) = instance.device_held() {
        row.insert("device_held".to_owned(), json!(held));
    }
    // #411 A35-S5: the instance's recovery ladder while it holds instead of climbing (what it
    // waits for, how long it has held, its limit), the status member as the Runtime answers it.
    if let Some(hold) = instance.ladder_busy_hold() {
        row.insert("ladder_busy_hold".to_owned(), json!(hold));
    }
    // Workflow #429 R-0b2 (register §1.243): what the instance does now, the status member as the
    // Runtime answers it; absent while it does none. No other read gives it, and it is never cut.
    if let Some(activity) = instance.activity() {
        row.insert("activity".to_owned(), json!(activity));
    }
    // Workflow #526 standby read: how the instance's standby stands, the status member as the
    // Runtime answers it; absent where the status did not ask it.
    if let Some(standby) = instance.standby() {
        row.insert(STANDBY.to_owned(), json!(standby));
    }
    // Workflow #390 九处-1 (board #390 comment 6095942731, item 1; corrected ruling 4): whether the
    // instance's emulator runs, as the Runtime last read it, with the time of that reading;
    // `{state: unknown}` without one. Always answered and never cut.
    row.insert(
        "emulator_state".to_owned(),
        json!(instance.emulator_state()),
    );
    if let Some(monitor) = monitor.filter(|monitor| monitor.policy().is_some()) {
        row.insert(
            "monitor".to_owned(),
            json!({"policy": monitor.policy(), "state": monitor.state()}),
        );
    }
    Value::Object(row)
}

/// Workflow #386 SR-6b, MCP-19b (register §1.144 M19B-3; scheduling model §8.2 item 4): each
/// instance row of `rows` whose alias has an entry in `explanation` gains that entry's
/// `not_running` row verbatim; a row without one gains nothing (the latest evaluation since the
/// Runtime started had no decision for its instance, or none has run). A read that failed is one
/// warning (the client's failure) and marks the overview incomplete, and no row gains the member.
fn not_running_rows(
    rows: &mut Value,
    explanation: Result<RuntimeScheduleExplanation, RuntimeClientError>,
    warnings: &mut Vec<Warning>,
    incomplete: &mut bool,
) {
    let explanation = match explanation {
        Ok(explanation) => explanation,
        Err(error) => {
            warnings.push(Warning::Runtime(error));
            *incomplete = true;
            return;
        }
    };
    let not_running = crate::schedule::not_running_by_alias(&explanation);
    for row in rows.as_array_mut().into_iter().flatten() {
        let found = row
            .get("alias")
            .and_then(Value::as_str)
            .and_then(|alias| not_running.get(alias))
            .cloned();
        if let Some(found) = found {
            row[NOT_RUNNING] = found;
        }
    }
}

/// `{package, observed_at_unix_ms}` (Workflow #389 MCP-5b, command table §4.6, D10): the
/// instance's program fact `application.foreground`, the package the Runtime last saw in front and
/// recorded when it changed (since 0.12.185 the switch before a run and an external step's check);
/// so it is the last one seen, not a live
/// read. `None` when the instance has no such fact: no block and no error. The Runtime writes the
/// package as text (`record_foreground_application`), the one value this block reads.
fn foreground(facts: &RuntimeFactSnapshot, instance_id: InstanceId) -> Option<Value> {
    facts
        .records
        .iter()
        .find_map(|record| match (&record.scope, &record.value) {
            (RuntimeFactScope::Instance { instance_id: scope }, FactValue::String(package))
                if *scope == instance_id && record.key == APPLICATION_FOREGROUND_FACT_KEY =>
            {
                Some(json!({
                    "package": package,
                    "observed_at_unix_ms": record.observed_at_unix_ms,
                }))
            }
            _ => None,
        })
}

/// Workflow #479 F-2: the program facts the Runtime records at its start for an iOS handset, its
/// device system and whether a phone is bound to it (`host/device_link.rs`).
const DEVICE_SYSTEM_FACT_KEY: &str = "device.system";
const DEVICE_BOUND_FACT_KEY: &str = "device.bound";

/// Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): `{kind: "handset", system,
/// bound}` of an instance whose program facts hold its device system (an iOS handset: the Runtime
/// records it for no other instance), `bound` whether the private binding file binds a phone to
/// it; `None` for every other instance, an Android handset among them ([`android_handset_rows`]).
pub(crate) fn handset_device(
    facts: &RuntimeFactSnapshot,
    instance_id: InstanceId,
) -> Option<Value> {
    let fact = |key: &str| {
        facts
            .records
            .iter()
            .find(|record| {
                record.scope == (RuntimeFactScope::Instance { instance_id }) && record.key == key
            })
            .map(|record| &record.value)
    };
    let Some(FactValue::String(system)) = fact(DEVICE_SYSTEM_FACT_KEY) else {
        return None;
    };
    let mut device = Map::new();
    device.insert("kind".to_owned(), json!("handset"));
    device.insert("system".to_owned(), json!(system));
    if let Some(FactValue::Boolean(bound)) = fact(DEVICE_BOUND_FACT_KEY) {
        device.insert("bound".to_owned(), json!(bound));
    }
    Some(Value::Object(device))
}

/// Since 0.12.205 (`contracts/device-binding.md`, "Unbound handset"): each row of `rows` whose instance
/// `read` names as an Android handset gains what an iOS handset's row has ([`handset_device`]): `{kind:
/// "handset", system: "android", bound}`, `bound` whether a phone is bound to it in the registration the
/// Runtime runs with. Nothing of the phone is said, its key neither. Every other row stays as it was. A
/// read that failed is one warning (the client's failure) and marks the overview incomplete, and no row
/// gains the member.
fn android_handset_rows(
    rows: &mut Value,
    read: Result<RuntimeControlPlaneStatus, RuntimeClientError>,
    warnings: &mut Vec<Warning>,
    incomplete: &mut bool,
) {
    let status = match read {
        Ok(status) => status,
        Err(error) => {
            warnings.push(Warning::Runtime(error));
            *incomplete = true;
            return;
        }
    };
    for handset in status.handset_bindings().unwrap_or_default() {
        if handset.system != DeviceSystem::Android {
            continue;
        }
        let row = rows
            .as_array_mut()
            .into_iter()
            .flatten()
            .find(|row| row["alias"] == handset.instance_alias);
        if let Some(row) = row {
            row[HANDSET_DEVICE] = json!({
                "kind": "handset",
                "system": handset.system.as_str(),
                "bound": handset.device_key.is_some(),
            });
        }
    }
}

/// #479 TPL-ALLOW (`contracts/runtime-config.md`, "Template allowance"): the template allowance in
/// effect for `instance_id`, in thousandths: the value of its key
/// `instance.<instance id>.execution.template_allowance_milli` in the configuration's facts
/// (Workflow #515 INSTANCE-FACTS: the instance's own `config.parameters.instance.<instance id>`),
/// which the Runtime records again at each instruction; `None` where the configuration holds no
/// row of it (the instance has none).
fn template_allowance_milli(facts: &RuntimeFactSnapshot, instance_id: InstanceId) -> Option<i64> {
    let id = match json!(instance_id) {
        Value::String(text) => text,
        other => other.to_string(),
    };
    let key = actingcommand_runtime_config::instance_key(
        &id,
        actingcommand_runtime_config::execution::TEMPLATE_ALLOWANCE_MILLI,
    );
    let section = actingcommand_contract::config_instance_parameters_fact_key(&id);
    facts
        .records
        .iter()
        .filter(|record| record.key == section)
        .find_map(|record| match &record.value {
            FactValue::RecordList(rows) => {
                rows.iter()
                    .find_map(|row| match (row.get("key"), row.get("value")) {
                        (Some(FactScalar::String(name)), Some(FactScalar::Integer(milli)))
                            if *name == key =>
                        {
                            Some(*milli)
                        }
                        _ => None,
                    })
            }
            _ => None,
        })
}

/// The self-check fact keys the Runtime writes for each recorded backend open (Workflow #317
/// sc1, `record_backend_selfcheck_facts`): `backend.selfcheck.<entry>.<suffix>`, `<entry>`
/// being `input`, `capture` or `nemu`. `backend_selfcheck` reads two of the four suffixes.
const BACKEND_SELFCHECK_PREFIX: &str = "backend.selfcheck.";
const BACKEND_SELFCHECK_STATUS: &str = "status";
const BACKEND_SELFCHECK_CHECKED_AT: &str = "checked_at_unix_ms";

/// FACT-PREFIX: the program facts the blocks read, as the prefixes of one read: the configuration
/// the Runtime runs (`config.selection`), the active catalog with its compile warnings and its
/// provenance, the instances' parameters (Workflow #515 INSTANCE-FACTS: every instance's own
/// `config.parameters.instance.<instance id>`, the template allowance), and each instance's
/// foreground package, device system, binding and backend self-checks; since 0.12.197 also how the adb
/// gate stands, and since 0.12.205 how much is stored.
fn overview_fact_prefixes() -> [String; 11] {
    [
        ADB_GATE_FACT_KEY.to_owned(),
        STORAGE_FACT_KEY.to_owned(),
        CONFIG_SELECTION_FACT_KEY.to_owned(),
        CONFIG_CATALOG_FACT_KEY.to_owned(),
        actingcommand_contract::CONFIG_CATALOG_WARNINGS_FACT_KEY.to_owned(),
        actingcommand_contract::CONFIG_CATALOG_PROVENANCE_FACT_KEY.to_owned(),
        actingcommand_contract::CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX.to_owned(),
        APPLICATION_FOREGROUND_FACT_KEY.to_owned(),
        DEVICE_SYSTEM_FACT_KEY.to_owned(),
        DEVICE_BOUND_FACT_KEY.to_owned(),
        BACKEND_SELFCHECK_PREFIX.to_owned(),
    ]
}

/// `{<entry>: {status, checked_at_unix_ms}}` (#411 A7, register §1.98 A7-1): the last backend
/// self-check of each entry the instance's program facts hold, `status` verbatim as the Runtime
/// wrote it (`passed`, `failed` or `unknown`) and the time of that check. An entry without a
/// status fact (never checked, or invalidated at a rebind or stop) is omitted, so the object is
/// empty while no entry was checked. The facts are the record of every recorded open (start,
/// emulator control, resume, self-check, task), so a failed open shows `failed` until the next
/// passing one; nothing is probed for it.
fn backend_selfcheck(facts: &RuntimeFactSnapshot, instance_id: InstanceId) -> Value {
    let mut statuses = Map::new();
    let mut checked_at = Map::new();
    for record in &facts.records {
        if record.scope != (RuntimeFactScope::Instance { instance_id }) {
            continue;
        }
        let Some((entry, suffix)) = record
            .key
            .strip_prefix(BACKEND_SELFCHECK_PREFIX)
            .and_then(|rest| rest.split_once('.'))
        else {
            continue;
        };
        match (suffix, &record.value) {
            (BACKEND_SELFCHECK_STATUS, FactValue::String(status)) => {
                statuses.insert(entry.to_owned(), json!(status));
            }
            (BACKEND_SELFCHECK_CHECKED_AT, FactValue::Integer(unix_ms)) => {
                checked_at.insert(entry.to_owned(), json!(unix_ms));
            }
            _ => {}
        }
    }
    let entries = statuses
        .into_iter()
        .map(|(entry, status)| {
            let mut members = Map::new();
            members.insert("status".to_owned(), status);
            if let Some(unix_ms) = checked_at.remove(&entry) {
                members.insert("checked_at_unix_ms".to_owned(), unix_ms);
            }
            (entry, Value::Object(members))
        })
        .collect::<Map<_, _>>();
    Value::Object(entries)
}

/// `{root, state_root, build}`: the program root, the state root and, when the program root holds
/// `runtime\BUILD-MANIFEST.json`, its `commit_sha` and `source_artifact_name`. An unreadable
/// manifest is the warning `install_build_manifest_unreadable` (`path`), caused by the read
/// failure or the parser's `foreign_data_error`.
fn install_view(place: &Place<'_>, warnings: &mut Vec<Warning>) -> Value {
    let mut install = Map::new();
    if let Some(root) = place.root {
        install.insert("root".to_owned(), json!(root.display().to_string()));
    }
    if let Some(state_root) = place.state_root {
        install.insert(
            "state_root".to_owned(),
            json!(state_root.display().to_string()),
        );
    }
    let manifest = place
        .root
        .map(|root| root.join("runtime").join("BUILD-MANIFEST.json"))
        .filter(|manifest| manifest.is_file());
    if let Some(manifest) = manifest {
        let document = read_bounded(&manifest, MAX_MANIFEST_BYTES).and_then(|bytes| {
            serde_json::from_slice::<Value>(&bytes).map_err(|error| {
                Outcome::new(ContractCode::ForeignDataError)
                    .raw_source(RawSource::Json)
                    .raw_text(error.to_string())
                    .path(&manifest)
            })
        });
        match document {
            Ok(document) => {
                let mut build = Map::new();
                for key in ["commit_sha", "source_artifact_name"] {
                    if let Some(value) = document.get(key).filter(|value| value.is_string()) {
                        build.insert(key.to_owned(), value.clone());
                    }
                }
                install.insert("build".to_owned(), Value::Object(build));
            }
            Err(cause) => warnings.push(Warning::Outcome(
                Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                    .path(&manifest)
                    .caused_by(cause),
            )),
        }
    }
    Value::Object(install)
}

/// FGBG-1: the `runtime-client` revision from which a Runtime answers `emulator_host.pending_move`
/// to a `Status` that asks it (`with_pending_move`).
const PENDING_MOVE_REVISION: u64 = 25;
/// Since 0.12.205: the `runtime-client` revision from which a Runtime answers the phones its handsets
/// are bound to, to a `Status` that asks them (`with_handset_bindings`).
const HANDSET_BINDINGS_REVISION: u64 = 50;
/// Workflow #526 standby read: the `runtime-client` revision from which a Runtime answers the
/// instances' `standby` to a `Status` that asks it (`with_standby`).
const STANDBY_REVISION: u64 = 53;
/// The schema of a component interface declaration (`contracts/component-interfaces.md`).
const INTERFACES_SCHEMA: &str = "actingcommand.component-interfaces.v1";

/// What an overview's one Status read asks beside what every status answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StatusAsks {
    /// FGBG-1: `emulator_host.pending_move`.
    pending_move: bool,
    /// Workflow #526 standby read: the rows' `standby`.
    standby: bool,
}

/// FGBG-1: `emulator_host.pending_move` is asked only for its block and only of a Runtime whose
/// manifest declares it. Workflow #526 standby read: so is the rows' `standby`, and by no process that
/// prints for the console (`for_the_console`), whose reader may refuse a member it does not know. The
/// manifest is read only where one of them may be asked ([`client_revision`]).
fn status_asks(
    sections: Sections,
    for_the_console: bool,
    place: &Place<'_>,
    warnings: &mut Vec<Warning>,
) -> StatusAsks {
    let may_ask = StatusAsks {
        pending_move: sections.contains(Section::EmulatorHost),
        standby: sections.contains(Section::Instances) && !for_the_console,
    };
    if may_ask == StatusAsks::default() {
        return may_ask;
    }
    let revision = client_revision(place, sections.contains(Section::Install), warnings);
    let declares = |since: u64| revision.is_some_and(|max| max >= since);
    StatusAsks {
        pending_move: may_ask.pending_move && declares(PENDING_MOVE_REVISION),
        standby: may_ask.standby && declares(STANDBY_REVISION),
    }
}

/// Since 0.12.205: whether the Runtime of `place` answers what `revision` added to a `Status` that is
/// read apart from the overview's one ([`HANDSET_BINDINGS_REVISION`]): its manifest declares
/// `runtime-client` `revision` or later ([`client_revision`], whose `said` this is).
fn runtime_declares(
    place: &Place<'_>,
    revision: u64,
    said: bool,
    warnings: &mut Vec<Warning>,
) -> bool {
    client_revision(place, said, warnings).is_some_and(|max| max >= revision)
}

/// Workflow #526 standby read: why no row has its `standby` though `status` was asked for them, said
/// once beside the rows as the Runtime answers it; whether it was, which leaves the overview
/// incomplete.
fn standby_unread(status: &RuntimeControlPlaneStatus, result: &mut Map<String, Value>) -> bool {
    let Some(unread) = status.standby_unread() else {
        return false;
    };
    result.insert(STANDBY_UNREAD.to_owned(), json!(unread));
    true
}

/// FGBG-1, as Workflow #392 reads a Runtime's revisions before it asks `DisplayRuleView` (the
/// Runtime itself carries no revision a client could read): the last `runtime-client` revision the
/// Runtime of `place` answers, as its program root's `runtime\BUILD-MANIFEST.json` declares it
/// under `interfaces`, which says whether `pending_move` ([`PENDING_MOVE_REVISION`]) and the rows'
/// `standby` ([`STANDBY_REVISION`]) may be asked. Without a program root or that manifest, none:
/// the status is read as before. A manifest that cannot be read is taken as one that declares
/// none, and is said (`install_build_manifest_unreadable`) unless the install block of the same
/// overview says it already (`said`).
fn client_revision(place: &Place<'_>, said: bool, warnings: &mut Vec<Warning>) -> Option<u64> {
    let manifest = place
        .root
        .map(|root| root.join("runtime").join("BUILD-MANIFEST.json"))
        .filter(|manifest| manifest.is_file())?;
    let document = read_bounded(&manifest, MAX_MANIFEST_BYTES).and_then(|bytes| {
        serde_json::from_slice::<Value>(&bytes).map_err(|error| {
            Outcome::new(ContractCode::ForeignDataError)
                .raw_source(RawSource::Json)
                .raw_text(error.to_string())
                .path(&manifest)
        })
    });
    match document {
        Ok(document) => {
            let interfaces = document.get("interfaces").filter(|interfaces| {
                interfaces.get("schema_version").and_then(Value::as_str) == Some(INTERFACES_SCHEMA)
            })?;
            interfaces
                .pointer("/speaks/runtime-client/1")
                .and_then(Value::as_u64)
        }
        Err(cause) => {
            if !said {
                warnings.push(Warning::Outcome(
                    Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                        .path(&manifest)
                        .caused_by(cause),
                ));
            }
            None
        }
    }
}

// Workflow #434 LAB-5D (register §1.287, "Slice LAB-5D"): the cut of an overview to its caller's
// budget, moved unchanged from MCP's `ac_overview` (`mcp::observer`), with its order.

/// MCP-0 command table §4.9: the top-level blocks an overview cuts first, in this order, when its
/// answer does not fit its caller's budget. A slice that adds an overview block registers its
/// place here in the same PR; a block the answer does not hold is passed over. Workflow #432
/// AGT-1b: `agent_wake` is not here: it is a few members of the Status read and is never cut, nor
/// is Workflow #511 HOSTDESK-1's `emulator_host`, a few members of the same read, nor since 0.12.205
/// `storage`, a few numbers. #428
/// CW-1: `catalog.compile_warnings.items` is cut just before `catalog`; #428 SCHED-C1b:
/// `catalog.benefit_provenance.items` just before that. Since 0.12.197: `adb_gate.refused` goes before
/// all of them, a list `facts` gives whole, and the rest of `adb_gate`, a few members, is never cut.
const CUT_BLOCKS: [&str; 8] = [
    "host",
    "startup",
    "tagged_state",
    "ledger",
    "performance",
    "watchdog",
    "catalog",
    "config_generation",
];
/// Then each instance row's `standby` (Workflow #526 standby read: a status asked again gives it),
/// from the last row back, then each row's `run`, the same way, then each row's `monitor`, then each
/// row's `foreground` (Workflow #389 MCP-5b registers it last of the row blocks: it is the
/// smallest); then `install.build`.
const CUT_ROW_BLOCKS: [&str; 4] = [STANDBY, "run", "monitor", "foreground"];
/// #422 OV-24K: last of all, what the fact refresh waits for: its rows are the warnings an
/// operator needs (`fact_refresh_unbound`, …), so it outlasts every less urgent block.
const CUT_LAST: &str = "fact_refresh";
/// #422 OV-24K: the member of a cut answer listing what was cut, in the order it was cut.
const TRUNCATED: &str = "truncated";

/// Workflow #434 LAB-5D: the answer of `status`, `result`, within `budget`: whole without one;
/// with one, cut one block at a time until the budget takes it ([`cut_to_fit`]). A caller that
/// passes a budget says beside the answer that the whole did not fit, in its own measure (MCP's
/// warning `output_budget_exceeded` gives the whole answer's size as it sends it).
pub fn within_budget(mut result: Value, budget: Option<&Budget<'_>>) -> Value {
    if let Some(budget) = budget {
        cut_to_fit(&mut result, budget.fits);
    }
    result
}

/// Cuts `result`, an overview answer, one block at a time in the order of the MCP-0 command table
/// §4.9 until `fits` takes it: `adb_gate.refused` (since 0.12.197), then the top-level blocks of
/// [`CUT_BLOCKS`], then each instance row's `standby` (Workflow #526 standby read) from the last row
/// back, then each row's `run` the same way, then each row's `monitor`, then each row's
/// `foreground` (MCP-5b), then `install.build`, then `fact_refresh` (#422 OV-24K: its warnings
/// outlast every less urgent block). Each cut block leaves `<block>_truncated: true` where it was,
/// and `truncated` lists the JSON pointer of every cut block in the order it was cut (#422
/// OV-24K). The daemon, the global pause, each row's identity, `emulator_state` (Workflow #390
/// 九处-1), `backend_selfcheck` (#411 A7), `not_running` (Workflow #386 SR-6b, MCP-19b),
/// `activity` (Workflow #429 R-0b2), `pause`, `lease_active` and `queued`, `standby_unread`,
/// `incomplete` and each
/// `<block>_incomplete` are never cut: an answer that still does not fit when nothing is left to
/// cut is returned as it is, for the caller to refuse (MCP sends it with as many warnings in the
/// summary text as fit, or answers `output_budget_exceeded`).
pub fn cut_to_fit(result: &mut Value, fits: impl Fn(&Value) -> bool) {
    let mut cut = Vec::new();
    while !fits(result) {
        let Some(pointer) = cut_next(result) else {
            return;
        };
        cut.push(pointer);
        if let Some(members) = result.as_object_mut() {
            members.insert(TRUNCATED.to_owned(), json!(cut));
        }
    }
}

/// The next cut of [`cut_to_fit`]: the JSON pointer of the block it cut, `None` when nothing is
/// left to cut.
fn cut_next(result: &mut Value) -> Option<String> {
    let members = result.as_object_mut()?;
    let gate = Section::AdbGate.name();
    if let Some(block) = members.get_mut(gate).and_then(Value::as_object_mut)
        && block
            .get(ADB_GATE_REFUSED)
            .and_then(Value::as_array)
            .is_some_and(|refused| !refused.is_empty())
    {
        block.remove(ADB_GATE_REFUSED);
        block.insert(format!("{ADB_GATE_REFUSED}_truncated"), json!(true));
        return Some(format!("/{gate}/{ADB_GATE_REFUSED}"));
    }
    for block in CUT_BLOCKS {
        // #428 CW-1: the places of the catalog's compile warnings go just before the catalog
        // block, so their count and codes outlast them. #428 SCHED-C1b: the ids of the catalog's
        // provenance go first, before the warnings' places, their counts staying.
        for member in [CATALOG_BENEFIT_PROVENANCE, CATALOG_COMPILE_WARNINGS] {
            if block == Section::Catalog.name()
                && let Some(listed) = members
                    .get_mut(block)
                    .and_then(|catalog| catalog.get_mut(member))
                    .and_then(Value::as_object_mut)
                && listed.remove("items").is_some()
            {
                listed.insert("items_truncated".to_owned(), json!(true));
                return Some(format!("/{block}/{member}/items"));
            }
        }
        if members.remove(block).is_some() {
            members.insert(format!("{block}_truncated"), json!(true));
            return Some(format!("/{block}"));
        }
    }
    let instances = Section::Instances.name();
    for block in CUT_ROW_BLOCKS {
        let Some(rows) = members.get_mut(instances).and_then(Value::as_array_mut) else {
            break;
        };
        for (index, row) in rows.iter_mut().enumerate().rev() {
            if let Some(row) = row.as_object_mut()
                && row.remove(block).is_some()
            {
                row.insert(format!("{block}_truncated"), json!(true));
                return Some(format!("/{instances}/{index}/{block}"));
            }
        }
    }
    let install = Section::Install.name();
    if let Some(members) = members.get_mut(install).and_then(Value::as_object_mut)
        && members.remove("build").is_some()
    {
        members.insert("build_truncated".to_owned(), json!(true));
        return Some(format!("/{install}/build"));
    }
    if members.remove(CUT_LAST).is_some() {
        members.insert(format!("{CUT_LAST}_truncated"), json!(true));
        return Some(format!("/{CUT_LAST}"));
    }
    None
}

/// Reads a whole file of at most `limit` bytes: a failed open or read is `foreign_os_error`
/// with the `path` and `io_op`; a larger file is `mcp_file_too_large` with `path` and
/// `limit_bytes`. mcp-serve reads its files with it too (`mcp::runtime`).
pub fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, Outcome> {
    let file = fs::File::open(path)
        .map_err(|error| Outcome::from_io_error(&error, IoOp::Open).path(path))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| Outcome::from_io_error(&error, IoOp::Read).path(path))?;
    if bytes.len() as u64 > limit {
        return Err(Outcome::new(ActingctlCode::McpFileTooLarge)
            .path(path)
            .limit_bytes(limit));
    }
    Ok(bytes)
}

/// Runs `overview`; `None` leaves every other command to the CLI, unchanged. One result line on
/// stdout (Workflow #378 A5): the overview with `runtime_overview_reported`, or `{outcome}` with
/// the failure (a flag failure's developer line adds the usage) and exit 1.
pub fn dispatch(arguments: &[OsString]) -> Option<cli_line::Exit> {
    dispatch_on(arguments, Connection::per_call())
}

/// Workflow #434 LAB-5G1: [`dispatch`] on the caller's `connection`.
pub fn dispatch_on(arguments: &[OsString], connection: Connection<'_>) -> Option<cli_line::Exit> {
    dispatch_within(arguments, connection, None)
}

/// Workflow #434 LAB-5G1b: [`dispatch_on`] within the caller's `budget`: none, the whole overview,
/// as the command line prints it; with one, [`within_budget`], its warnings beside it as before.
pub fn dispatch_within(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&Budget<'_>>,
) -> Option<cli_line::Exit> {
    if arguments.first()?.to_str()? != "overview" {
        return None;
    }
    Some(match run(arguments, connection, budget) {
        Ok(members) => cli_line::success(
            members,
            &Outcome::new(ActingctlCode::RuntimeOverviewReported),
        ),
        Err(failure @ Failure::Argument { .. }) => {
            cli_line::failure(&failure.outcome(), Some(USAGE))
        }
        Err(failure) => cli_line::failure(&failure.outcome(), None),
    })
}

fn run(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&Budget<'_>>,
) -> Result<Map<String, Value>, Failure> {
    let (state_root, root, request) = parse(arguments)?;
    let deadline = Instant::now() + CLI_READ_BUDGET;
    let install_root = install_root(root.as_deref()).map_err(Failure::Install)?;
    let place = Place {
        root: install_root.as_deref(),
        install_root: install_root.as_deref(),
        state_root: Some(&state_root),
    };
    let detail = cli_line::detail().unwrap_or(Detail::Full);
    let client = connection.reach(&state_root, identity);
    let connection = match &client {
        Ok(client) => Ok(&**client),
        Err(error) => Err(daemon_error(error, &state_root, detail)),
    };
    let envelope = |outcome: &Outcome| cli_line::outcome_value(outcome, detail);
    let overview = read(connection, &request, &place, deadline, &envelope)?;
    // Workflow #434 LAB-5G1b: the overview whole without a budget, as before (`within_budget`
    // gives it back unchanged); with one, cut to it.
    let mut members = cli_line::members(
        within_budget(Value::Object(overview.result), budget),
        "overview",
    );
    if !overview.warnings.is_empty() {
        let warnings = overview
            .warnings
            .iter()
            .map(|warning| match warning {
                Warning::Outcome(outcome) => cli_line::warning(outcome),
                Warning::Runtime(error) => cli_line::warning(&error.outcome()),
            })
            .collect();
        members.insert("warnings".to_owned(), Value::Array(warnings));
    }
    Ok(members)
}

/// actingd does not answer for this state root: `{class, outcome}` as mcp-serve's daemon block
/// writes it, the class the client's and the outcome `runtime_unavailable` with the state root,
/// caused by the client's outcome.
fn daemon_error(error: &RuntimeClientError, state_root: &Path, detail: Detail) -> Value {
    let outcome = Outcome::new(RuntimeErrorCode::RuntimeUnavailable)
        .state_root(state_root)
        .caused_by(error.outcome());
    json!({
        "class": error.disposition().as_str(),
        "outcome": cli_line::outcome_value(&outcome, detail),
    })
}

/// The install root, found as mcp-serve finds it (`mcp::runtime`, command table D5): `--root`, else
/// the install root this executable runs from, when it runs from one. Since 0.12.200 an A/B
/// installation, of this process or of `--root`, is refused as the installer refuses it
/// (`locate::refuse_ab_process`, `locate::refuse_ab_root`).
fn install_root(root: Option<&Path>) -> Result<Option<PathBuf>, Outcome> {
    locate::refuse_ab_process(InstallLocation::Status)?;
    if let Some(root) = root {
        locate::refuse_given_root(root)?;
    }
    Ok(root
        .map(Path::to_path_buf)
        .or_else(crate::packs::executable_install_root))
}

/// Workflow #434 LAB-5B1: the flags `overview` takes, each with a value; [`parse`] refuses any
/// other as `unknown`.
pub const FLAGS: [&str; 4] = ["--state-root", "--root", "--instance", "--sections"];

/// `--state-root` (required), `--root` and the flags of §4.9, each at most once and with a
/// value; any other flag, a repeated one or a malformed value is `actingctl_usage_invalid` with
/// the flag (`argument`) and what is wrong with it (`argument_problem`). `--sections` is a
/// comma-separated list of block names.
fn parse(arguments: &[OsString]) -> Result<(PathBuf, Option<PathBuf>, OverviewRequest), Failure> {
    let mut state_root = None;
    let mut root = None;
    let mut instance = None;
    let mut sections = None;
    let mut rest = arguments[1..].iter();
    while let Some(flag) = rest.next() {
        // Workflow #434 LAB-5B1: the flags it takes are [`FLAGS`].
        if flag.to_str().is_some_and(|name| !FLAGS.contains(&name)) {
            return Err(Failure::argument(flag, ArgumentProblem::Unknown));
        }
        let (name, slot) = match flag.to_str() {
            Some(name @ "--state-root") => (name, &mut state_root),
            Some(name @ "--root") => (name, &mut root),
            Some(name @ "--instance") => (name, &mut instance),
            Some(name @ "--sections") => (name, &mut sections),
            Some(_) => return Err(Failure::argument(flag, ArgumentProblem::Unknown)),
            None => return Err(Failure::argument(flag, ArgumentProblem::NotUtf8)),
        };
        let value = rest
            .next()
            .ok_or_else(|| Failure::argument(name, ArgumentProblem::ValueMissing))?
            .to_str()
            .ok_or_else(|| Failure::argument(name, ArgumentProblem::NotUtf8))?;
        if value.trim().is_empty() {
            return Err(Failure::argument(name, ArgumentProblem::ValueMissing));
        }
        if slot.replace(value.to_owned()).is_some() {
            return Err(Failure::argument(name, ArgumentProblem::Repeated));
        }
    }
    let sections = match sections {
        None => Sections::ALL,
        Some(text) => Sections::parse(text.split(','))
            .ok_or_else(|| Failure::argument("--sections", ArgumentProblem::NotRecognised))?,
    };
    let state_root =
        state_root.ok_or_else(|| Failure::argument("--state-root", ArgumentProblem::Required))?;
    Ok((
        PathBuf::from(state_root),
        root.map(PathBuf::from),
        OverviewRequest { instance, sections },
    ))
}

/// Workflow #434 LAB-5B1 (test builds and, since Workflow #434 LW-1, the feature `test-hooks`, for
/// `core_ops::handed_refusal`): [`parse`]'s refusal of the words [`dispatch_within`]
/// is given, if any.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn parse_refusal(arguments: &[OsString]) -> Option<Outcome> {
    parse(arguments).err().map(|failure| failure.outcome())
}

// Test-only: Workflow #389 MCP-9a (MCP-0 command table v1.1 §4.10; register A5), the catalog and
// configuration generation blocks of the overview and the binding lines.
// Workflow #515 INSTANCE-FACTS: the template allowance is read from the instance's own
// configuration fact, which the overview's one fact read asks for by the instances' prefix.
#[cfg(test)]
mod gate_515_instance_facts;

// Since 0.12.205: the watchdog's block is read after every read of the Runtime.
#[cfg(test)]
mod watchdog_last_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::codes::SanitizationCode;
    use actingcommand_contract::outcome::Category;
    use actingcommand_contract::{
        ApprovalDisposition, ConfigSelection, EmulatorRunningState, IdentifierIssuer,
        InstanceActivity, InstanceActivityKind, OriginModule, RuntimeFactRecord,
        ScheduleExplanationInstance, ScheduleExplanationNotRunning,
    };
    use tempfile::TempDir;

    fn facts(records: Vec<RuntimeFactRecord>) -> RuntimeFactSnapshot {
        RuntimeFactSnapshot {
            schema_version: "neutral".to_owned(),
            ledger_position: 1,
            taken_at_unix_ms: 1,
            snapshot_id: 1,
            part: 1,
            parts: 1,
            records,
        }
    }

    fn outcomes(warnings: &[Warning]) -> Vec<Outcome> {
        warnings
            .iter()
            .map(|warning| match warning {
                Warning::Outcome(outcome) => outcome.clone(),
                Warning::Runtime(error) => panic!("a Runtime warning: {}", error.outcome()),
            })
            .collect()
    }

    // Since 0.12.205: the row of an Android handset says whether a phone is bound to it, as an iOS
    // handset's row does, and nothing of the phone; every other row is as it was; a read that failed is a
    // warning. Only a Runtime whose manifest declares `runtime-client` 50 is asked.
    #[test]
    fn s2_an_android_handsets_row_says_whether_a_phone_is_bound_to_it() {
        use actingcommand_contract::{ExecutionBackendProvenance, RuntimeHandsetBinding};

        const UNBOUND: &str = "neutral.unbound";
        const BOUND: &str = "neutral.bound";
        const TABLET: &str = "neutral.tablet";
        const EMULATOR: &str = "neutral.emulator";
        let ids = IdentifierIssuer::new().expect("issuer");
        let key = |digit: &str| format!("sha256:{}", digit.repeat(64));
        let mut instances = Vec::new();
        let mut bindings = Vec::new();
        for (alias, handset) in [
            (BOUND, Some((DeviceSystem::Android, Some(key("a"))))),
            (EMULATOR, None),
            (TABLET, Some((DeviceSystem::Ios, Some(key("b"))))),
            (UNBOUND, Some((DeviceSystem::Android, None))),
        ] {
            let instance_id = *ids.mint_instance_id().expect("instance id").transport();
            instances.push(
                RuntimeInstanceStatus::new(alias, instance_id, false, 0, false, false, false)
                    .expect("instance status")
                    .with_backend_metadata(ExecutionBackendProvenance::PhysicalDevice, None),
            );
            if let Some((system, device_key)) = handset {
                bindings.push(RuntimeHandsetBinding {
                    instance_id,
                    instance_alias: alias.to_owned(),
                    system,
                    device_group: None,
                    device_key,
                });
            }
        }
        let epoch = *ids.mint_owner_epoch().expect("owner epoch").transport();
        let status = RuntimeControlPlaneStatus::new(epoch, instances)
            .expect("status")
            .with_handset_bindings(bindings)
            .expect("the registered handsets");
        let before = json!([
            {"alias": BOUND},
            {"alias": EMULATOR},
            // As the facts have said it since Workflow #479 F-2.
            {"alias": TABLET, "device": {"kind": "handset", "system": "ios", "bound": true}},
            {"alias": UNBOUND},
        ]);

        let mut rows = before.clone();
        let (mut warnings, mut incomplete) = (Vec::new(), false);
        android_handset_rows(&mut rows, Ok(status), &mut warnings, &mut incomplete);
        let mut expected = before.clone();
        expected[0]["device"] = json!({"kind": "handset", "system": "android", "bound": true});
        expected[3]["device"] = json!({"kind": "handset", "system": "android", "bound": false});
        assert_eq!(rows, expected);
        assert!(warnings.is_empty() && !incomplete);

        let Err(failed) = RuntimeClient::connect(crate::front::client_config("")) else {
            panic!("a client without a state root is refused before any I/O");
        };
        let mut rows = before.clone();
        android_handset_rows(&mut rows, Err(failed), &mut warnings, &mut incomplete);
        assert_eq!(rows, before);
        assert!(incomplete);
        assert!(matches!(warnings.as_slice(), [Warning::Runtime(_)]));

        let temp = TempDir::new().expect("tempdir");
        let asked = |max: Option<u64>| {
            let root = temp.path().join(format!("root-{max:?}"));
            fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
            if let Some(max) = max {
                fs::write(
                    root.join("runtime").join("BUILD-MANIFEST.json"),
                    json!({"interfaces": {
                        "schema_version": INTERFACES_SCHEMA,
                        "speaks": {"runtime-client": [18, max]},
                    }})
                    .to_string(),
                )
                .expect("a manifest");
            }
            let place = Place {
                root: Some(&root),
                install_root: None,
                state_root: None,
            };
            let mut warnings = Vec::new();
            let asked = runtime_declares(&place, HANDSET_BINDINGS_REVISION, false, &mut warnings);
            assert!(warnings.is_empty(), "{max:?}");
            asked
        };
        assert!(!asked(None) && !asked(Some(49)));
        assert!(asked(Some(50)) && asked(Some(51)));
    }

    // Register A5: the catalog block is the active generation as `config.catalog` names it, its
    // versions as numbers and each optional member only when present; null while no generation
    // is active; a record that does not read back is refused (invalid_fact_snapshot_record).
    #[test]
    fn mcp9a_catalog_is_the_active_generation_null_without_one_and_refused_when_unreadable() {
        let hash = format!("sha256:{}", "a".repeat(64));
        let event = "evt_0123456789abcdef0123456789abcdef";
        let active = ConfigCatalog {
            catalog_id: "neutral.catalog".to_owned(),
            catalog_version: 3,
            catalog_hash: hash.clone(),
            activated_event_id: event.to_owned(),
            approval_id: Some("approval:neutral".to_owned()),
            approval_disposition: Some(ApprovalDisposition::Approved),
            previous_catalog_id: Some("neutral.catalog".to_owned()),
            previous_catalog_version: Some(2),
        };
        let block = |catalog: &ConfigCatalog| {
            catalog_block(&facts(vec![
                catalog.to_fact_record(1, OriginModule::Policy),
            ]))
            .expect("the catalog block")
        };
        assert_eq!(
            block(&active),
            json!({
                "catalog_id": "neutral.catalog",
                "catalog_version": 3,
                "catalog_hash": hash,
                "activated_event_id": event,
                "approval_id": "approval:neutral",
                "approval_disposition": "approved",
                "previous_catalog_id": "neutral.catalog",
                "previous_catalog_version": 2,
            })
        );
        let first = ConfigCatalog {
            approval_id: None,
            approval_disposition: None,
            previous_catalog_id: None,
            previous_catalog_version: None,
            ..active
        };
        assert_eq!(
            block(&first),
            json!({
                "catalog_id": "neutral.catalog",
                "catalog_version": 3,
                "catalog_hash": hash,
                "activated_event_id": event,
            })
        );
        assert_eq!(
            catalog_block(&facts(Vec::new())).expect("no active generation"),
            Value::Null
        );
        let unreadable = RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: CONFIG_CATALOG_FACT_KEY.to_owned(),
            value: FactValue::String("neutral".to_owned()),
            observed_at_unix_ms: 1,
            source: OriginModule::Policy,
            ttl_ms: None,
        };
        let refusal = catalog_block(&facts(vec![unreadable])).expect_err("an unreadable record");
        assert!(
            refusal.is(SanitizationCode::InvalidFactSnapshotRecord),
            "{refusal}"
        );
    }

    // #428 CW-1 (register §1.290; coordinator work order rd-1110/brief-cw1.md): the catalog block
    // carries the active composed generation's compile warnings as `config.catalog_warnings`
    // holds them, as the workbench writes it: {count, codes, items}. Without the fact, and with the
    // fact recorded empty, the block is MCP-9a's, byte for byte.
    #[test]
    fn cw1_the_catalog_block_shows_the_compile_warnings_and_is_unchanged_without_them() {
        use actingcommand_contract::{CatalogCompileWarning, ConfigCatalogWarnings};

        let active = ConfigCatalog {
            catalog_id: "standard-packs".to_owned(),
            catalog_version: 7,
            catalog_hash: format!("sha256:{}", "c".repeat(64)),
            activated_event_id: "evt_0123456789abcdef0123456789abcdef".to_owned(),
            approval_id: None,
            approval_disposition: None,
            previous_catalog_id: None,
            previous_catalog_version: None,
        };
        let catalog = active.to_fact_record(1, OriginModule::Policy);
        let place = |game: &str, pointer: &str| CatalogCompileWarning {
            warning: "pool_lines_unvalued".to_owned(),
            game: Some(game.to_owned()),
            pointer: pointer.to_owned(),
        };
        let warnings = ConfigCatalogWarnings::of(&[
            place("neutral-game-b", "/pools/1/stop_line"),
            place("neutral-game-a", "/pools/0/stop_line"),
            place("neutral-game-a", "/pools/0/stop_line"),
        ]);
        let shown = catalog_block(&facts(vec![
            catalog.clone(),
            warnings.to_fact_record(2, OriginModule::Policy),
        ]))
        .expect("the catalog block");
        let mut expected = json!(active);
        expected["compile_warnings"] = json!({
            "count": 2,
            "codes": ["pool_lines_unvalued"],
            "items": [
                {"warning": "pool_lines_unvalued", "game": "neutral-game-a", "pointer": "/pools/0/stop_line"},
                {"warning": "pool_lines_unvalued", "game": "neutral-game-b", "pointer": "/pools/1/stop_line"},
            ],
        });
        assert_eq!(
            serde_json::to_string(&shown).expect("the block"),
            serde_json::to_string(&expected).expect("the expected block")
        );

        let before = serde_json::to_string(&json!(active)).expect("MCP-9a's block");
        let empty = ConfigCatalogWarnings::of(&[]).to_fact_record(3, OriginModule::Policy);
        for (case, records) in [
            ("no fact", vec![catalog.clone()]),
            ("the fact recorded empty", vec![catalog, empty]),
        ] {
            let block = catalog_block(&facts(records)).expect("the catalog block");
            assert_eq!(
                serde_json::to_string(&block).expect("the block"),
                before,
                "{case}"
            );
        }
    }

    // #428 CW-1 fix 1 (coordinator work order rd-1110/brief-cw1-fix1.md item 4, Fail Loud): past
    // the fact's 256 rows nothing is left out silently. The place rows are cut first, then the
    // count rows; the fact ends with the cut row {counts_omitted, places_omitted} and reads back
    // as written, and the catalog block says how many items and count rows are missing.
    #[test]
    fn cw1_a_cut_fact_and_the_catalog_block_say_how_many_rows_are_missing() {
        use actingcommand_contract::{
            CatalogCompileWarning, ConfigCatalogWarnings, MAX_RUNTIME_FACT_RECORD_ROWS,
        };
        use std::collections::BTreeMap;

        let catalog = ConfigCatalog {
            catalog_id: "standard-packs".to_owned(),
            catalog_version: 7,
            catalog_hash: format!("sha256:{}", "c".repeat(64)),
            activated_event_id: "evt_0123456789abcdef0123456789abcdef".to_owned(),
            approval_id: None,
            approval_disposition: None,
            previous_catalog_id: None,
            previous_catalog_version: None,
        }
        .to_fact_record(1, OriginModule::Policy);
        let warning = |game: String, pointer: String| CatalogCompileWarning {
            warning: "pool_lines_unvalued".to_owned(),
            game: Some(game),
            pointer,
        };
        // 300 places in one game's file: one count row, 254 place rows and the cut row.
        let places = (0..300)
            .map(|index| {
                warning(
                    "neutral-game-a".to_owned(),
                    format!("/pools/{index}/stop_line"),
                )
            })
            .collect::<Vec<_>>();
        // One place in each of 300 games' files: 255 count rows and the cut row.
        let games = (0..300)
            .map(|index| {
                warning(
                    format!("neutral-game-{index:03}"),
                    "/pools/0/stop_line".to_owned(),
                )
            })
            .collect::<Vec<_>>();
        for (case, warnings, count, items, items_omitted, counts_omitted) in [
            ("place rows cut", places, 300, 254_usize, 46_i64, 0_i64),
            ("count rows cut too", games, 255, 0, 300, 45),
        ] {
            let cut = ConfigCatalogWarnings::of(&warnings);
            let record = cut.to_fact_record(2, OriginModule::Policy);
            let FactValue::RecordList(rows) = &record.value else {
                panic!("{case}: a record list");
            };
            assert_eq!(rows.len(), MAX_RUNTIME_FACT_RECORD_ROWS, "{case}");
            assert_eq!(
                rows.last(),
                Some(&BTreeMap::from([
                    (
                        "counts_omitted".to_owned(),
                        FactScalar::Integer(counts_omitted)
                    ),
                    (
                        "places_omitted".to_owned(),
                        FactScalar::Integer(items_omitted)
                    ),
                ])),
                "{case}"
            );
            assert_eq!(
                ConfigCatalogWarnings::from_fact_record(&record).expect("the fact reads back"),
                cut,
                "{case}"
            );

            let block =
                catalog_block(&facts(vec![catalog.clone(), record])).expect("the catalog block");
            let shown = &block["compile_warnings"];
            assert_eq!(shown["count"], json!(count), "{case}: {shown}");
            assert_eq!(shown["codes"], json!(["pool_lines_unvalued"]), "{case}");
            assert_eq!(
                shown["items"].as_array().map(Vec::len),
                Some(items),
                "{case}"
            );
            assert_eq!(shown["items_omitted"], json!(items_omitted), "{case}");
            assert_eq!(shown["counts_omitted"], json!(counts_omitted), "{case}");
        }
    }

    // #428 SCHED-C1b (register §1.299; coordinator work order rd-1111/brief-sched-c1b.md), as CW-1
    // fix 1: past the fact's 256 rows nothing is left out silently. The id rows are cut first,
    // then the count rows; the fact ends with the cut row {counts_omitted, ids_omitted} and reads
    // back as written, its rows spelled `{game, kind, origin, count}` and `{game, kind, origin,
    // id}`, and the catalog block's provenance says how many items and count rows are missing.
    #[test]
    fn sched_c1b_c_a_cut_fact_and_the_catalog_block_say_how_many_rows_are_missing() {
        use actingcommand_contract::{
            CatalogProvenanceEntry, CatalogValueKind, CatalogValueOrigin, ConfigCatalogProvenance,
            MAX_RUNTIME_FACT_RECORD_ROWS,
        };
        use std::collections::BTreeMap;

        let catalog = ConfigCatalog {
            catalog_id: "standard-packs".to_owned(),
            catalog_version: 7,
            catalog_hash: format!("sha256:{}", "c".repeat(64)),
            activated_event_id: "evt_0123456789abcdef0123456789abcdef".to_owned(),
            approval_id: None,
            approval_disposition: None,
            previous_catalog_id: None,
            previous_catalog_version: None,
        }
        .to_fact_record(1, OriginModule::Policy);
        let entry = |game: String, id: String| CatalogProvenanceEntry {
            game,
            kind: CatalogValueKind::FixedValue,
            origin: CatalogValueOrigin::Pack,
            id,
        };
        // 300 fixed values in one game's file: one count row, 254 id rows and the cut row.
        let ids = (0..300)
            .map(|index| entry("neutral-game-a".to_owned(), format!("rule.{index:03}")))
            .collect::<Vec<_>>();
        // One fixed value in each of 300 games' files: 255 count rows and the cut row.
        let games = (0..300)
            .map(|index| entry(format!("neutral-game-{index:03}"), "rule.a".to_owned()))
            .collect::<Vec<_>>();
        for (case, entries, count, items, ids_omitted, counts_omitted) in [
            ("id rows cut", ids, 300, 254_usize, 46_i64, 0_i64),
            ("count rows cut too", games, 255, 0, 300, 45),
        ] {
            let cut = ConfigCatalogProvenance::of(&entries);
            let record = cut.to_fact_record(2, OriginModule::Policy);
            let FactValue::RecordList(rows) = &record.value else {
                panic!("{case}: a record list");
            };
            assert_eq!(rows.len(), MAX_RUNTIME_FACT_RECORD_ROWS, "{case}");
            let members = rows[0].keys().map(String::as_str).collect::<Vec<_>>();
            assert_eq!(members, ["count", "game", "kind", "origin"], "{case}");
            let text = |value: &str| FactScalar::String(value.to_owned());
            assert_eq!(rows[0].get("kind"), Some(&text("fixed_value")), "{case}");
            assert_eq!(rows[0].get("origin"), Some(&text("pack")), "{case}");
            let id_rows = rows.iter().filter(|row| row.contains_key("id")).count();
            assert_eq!(id_rows, items, "{case}");
            assert_eq!(
                rows.last(),
                Some(&BTreeMap::from([
                    (
                        "counts_omitted".to_owned(),
                        FactScalar::Integer(counts_omitted)
                    ),
                    ("ids_omitted".to_owned(), FactScalar::Integer(ids_omitted)),
                ])),
                "{case}"
            );
            assert_eq!(
                ConfigCatalogProvenance::from_fact_record(&record).expect("the fact reads back"),
                cut,
                "{case}"
            );

            let block =
                catalog_block(&facts(vec![catalog.clone(), record])).expect("the catalog block");
            let shown = &block["benefit_provenance"];
            assert_eq!(
                shown["fixed_value"],
                json!({"pack": count, "model": 0}),
                "{case}: {shown}"
            );
            assert_eq!(shown["valuation"], json!({"pack": 0, "model": 0}), "{case}");
            assert_eq!(
                shown["items"].as_array().map(Vec::len),
                Some(items),
                "{case}"
            );
            assert_eq!(shown["items_omitted"], json!(ids_omitted), "{case}");
            assert_eq!(shown["counts_omitted"], json!(counts_omitted), "{case}");
        }
    }

    // #428 SCHED-C1b (register §1.299; coordinator work order rd-1111/brief-sched-c1b.md;
    // contracts/standard-pack-schedule.md, "Provenance"): the catalog block carries who wrote the
    // active composed generation's values as `config.catalog_provenance` holds them, as the
    // workbench writes it: benefit_provenance {fixed_value {pack, model}, valuation {pack,
    // model}, items}. On an older state root without the fact, and with the fact recorded empty,
    // the block is MCP-9a's, byte for byte, as CW-1's member leaves it. Beside the compile
    // warnings, a cut to the budget takes the provenance's items first, then the warnings', then
    // the block, the counts staying while the block does.
    #[test]
    fn sched_c1b_d_the_catalog_block_shows_the_provenance_and_is_unchanged_without_the_fact() {
        use actingcommand_contract::CatalogValueKind::{FixedValue, Valuation};
        use actingcommand_contract::CatalogValueOrigin::{Model, Pack};
        use actingcommand_contract::{
            CatalogCompileWarning, CatalogProvenanceEntry, ConfigCatalogProvenance,
            ConfigCatalogWarnings,
        };

        let active = ConfigCatalog {
            catalog_id: "standard-packs".to_owned(),
            catalog_version: 7,
            catalog_hash: format!("sha256:{}", "c".repeat(64)),
            activated_event_id: "evt_0123456789abcdef0123456789abcdef".to_owned(),
            approval_id: None,
            approval_disposition: None,
            previous_catalog_id: None,
            previous_catalog_version: None,
        };
        let catalog = active.to_fact_record(1, OriginModule::Policy);
        let entry = |game: &str, kind, origin, id: &str| CatalogProvenanceEntry {
            game: game.to_owned(),
            kind,
            origin,
            id: id.to_owned(),
        };
        let provenance = ConfigCatalogProvenance::of(&[
            entry("neutral-b", Valuation, Model, "pool.b"),
            entry("neutral-a", Valuation, Pack, "pool.a"),
            entry("neutral-a", FixedValue, Pack, "rule.a"),
            entry("neutral-a", FixedValue, Model, "rule.b"),
        ]);
        let shown = catalog_block(&facts(vec![
            catalog.clone(),
            provenance.to_fact_record(2, OriginModule::Policy),
        ]))
        .expect("the catalog block");
        let mut expected = json!(active);
        expected["benefit_provenance"] = json!({
            "fixed_value": {"pack": 1, "model": 1},
            "valuation": {"pack": 1, "model": 1},
            "items": [
                {"game": "neutral-a", "kind": "fixed_value", "origin": "pack", "id": "rule.a"},
                {"game": "neutral-a", "kind": "fixed_value", "origin": "model", "id": "rule.b"},
                {"game": "neutral-a", "kind": "valuation", "origin": "pack", "id": "pool.a"},
                {"game": "neutral-b", "kind": "valuation", "origin": "model", "id": "pool.b"},
            ],
        });
        assert_eq!(
            serde_json::to_string(&shown).expect("the block"),
            serde_json::to_string(&expected).expect("the expected block")
        );

        let before = serde_json::to_string(&json!(active)).expect("MCP-9a's block");
        let empty = ConfigCatalogProvenance::of(&[]).to_fact_record(3, OriginModule::Policy);
        for (case, records) in [
            ("no fact", vec![catalog.clone()]),
            ("the fact recorded empty", vec![catalog.clone(), empty]),
        ] {
            let block = catalog_block(&facts(records)).expect("the catalog block");
            assert_eq!(
                serde_json::to_string(&block).expect("the block"),
                before,
                "{case}"
            );
        }

        let warnings = ConfigCatalogWarnings::of(&[CatalogCompileWarning {
            warning: "pool_lines_unvalued".to_owned(),
            game: Some("neutral-a".to_owned()),
            pointer: "/pools/0/stop_line".to_owned(),
        }]);
        let both = catalog_block(&facts(vec![
            catalog,
            warnings.to_fact_record(2, OriginModule::Policy),
            provenance.to_fact_record(2, OriginModule::Policy),
        ]))
        .expect("the catalog block");
        let start = json!({"catalog": both});
        let mut cut = start.clone();
        cut_to_fit(&mut cut, |candidate| {
            candidate["catalog"]["benefit_provenance"]
                .get("items")
                .is_none()
        });
        assert_eq!(
            cut["truncated"],
            json!(["/catalog/benefit_provenance/items"]),
            "{cut}"
        );
        let mut kept = start["catalog"].clone();
        let listed = kept["benefit_provenance"]
            .as_object_mut()
            .expect("the provenance");
        listed.remove("items");
        listed.insert("items_truncated".to_owned(), json!(true));
        assert_eq!(cut["catalog"], kept, "{cut}");

        let mut everything = start.clone();
        cut_to_fit(&mut everything, |_| false);
        assert_eq!(
            everything["truncated"],
            json!([
                "/catalog/benefit_provenance/items",
                "/catalog/compile_warnings/items",
                "/catalog",
            ]),
            "{everything}"
        );
    }

    // §4.10, since 0.12.200: a Runtime of a single-location root records no generation in
    // `config.selection` and its config_generation block is empty; a fact a Runtime started from an
    // A/B installation recorded still reads, its generation as `running`; `selected` is never there.
    // #422 OV-24K: the warning config_generation_mismatch names the root's configuration (`path`) when
    // its sha256 is not the one the Runtime read; otherwise there is no warning.
    #[test]
    fn config_generation_reads_an_old_fact_and_warns_only_of_another_file() {
        let read = format!("sha256:{}", "b".repeat(64));
        let running = |generation: Option<u64>| {
            facts(vec![
                ConfigSelection {
                    config_generation: generation,
                    config_sha256: read.clone(),
                    defaults_sha256: format!("sha256:{}", "c".repeat(64)),
                }
                .to_fact_record(1, OriginModule::Runtime),
            ])
        };
        let file = |config_sha256: &str| Selected {
            config: PathBuf::from("neutral-install").join("actingd.config.json"),
            config_sha256: Some(config_sha256.to_owned()),
        };
        let another = format!("sha256:{}", "d".repeat(64));
        let cases = [
            (Some(running(None)), file(&read), json!({}), false),
            (Some(running(None)), file(&another), json!({}), true),
            (
                Some(running(Some(7))),
                file(&read),
                json!({"running": 7}),
                false,
            ),
            (None, file(&read), json!({}), false),
        ];
        for (facts, selected, block, mismatch) in cases {
            let mut warnings = Vec::new();
            assert_eq!(
                config_generation_block(facts.as_ref(), Some(&selected), &mut warnings),
                block
            );
            let warnings = outcomes(&warnings);
            if mismatch {
                assert!(
                    matches!(
                        warnings.as_slice(),
                        [warning] if warning.is(ActingctlCode::ConfigGenerationMismatch)
                            && warning.category() == Category::Warning
                            && warning.value("path").is_some()
                    ),
                    "{block}: {warnings:?}"
                );
            } else {
                assert!(warnings.is_empty(), "{block}: {warnings:?}");
            }
        }
    }

    // §4.10, M-PKG §5.5: each binding of the root's configuration whose path is missing is one
    // package_binding_unreadable naming its instance; a readable binding gives none.
    #[test]
    fn mcp9a_each_unreadable_binding_of_the_selected_configuration_is_one_warning() {
        let root = TempDir::new().expect("tempdir");
        let package = root.path().join("packages").join("startup-a");
        fs::create_dir_all(&package).expect("create the package folder");
        fs::write(
            package.join("control.json"),
            json!({"package_id": "neutral.startup"}).to_string(),
        )
        .expect("write control.json");
        fs::write(
            root.path().join("actingd.config.json"),
            json!({
                "instances": [
                    {
                        "alias": "node-a",
                        "instance_id": "neutral-a",
                        "startup_package": {"package": "packages/startup-a"},
                    },
                    {
                        "alias": "node-b",
                        "instance_id": "neutral-b",
                        "startup_package": {"package": "packages/startup-missing"},
                    },
                ],
            })
            .to_string(),
        )
        .expect("write the configuration");
        let place = Place {
            root: None,
            install_root: Some(root.path()),
            state_root: None,
        };
        let mut warnings = Vec::new();
        let selected = selected_config(&place, &mut warnings).expect("the root's configuration");
        assert_eq!(selected.config, root.path().join("actingd.config.json"));
        let warnings = outcomes(&warnings);
        assert!(
            matches!(
                warnings.as_slice(),
                [warning] if warning.is(ActingctlCode::PackageBindingUnreadable)
                    && warning.value("alias") == Some(&json!("node-b"))
            ),
            "{warnings:?}"
        );
    }

    // Workflow #390 九处-1 (board #390 comment 6095942731, item 1; corrected ruling 4 of wave
    // 18): each overview row shows whether its instance's emulator runs as the Runtime last read
    // it: `on` or `off` with the reading's time, and `unknown`, never `off`, when the Runtime
    // holds no reading.
    #[test]
    fn nine1_each_overview_row_shows_its_emulator_as_last_read_with_the_time() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let instance = |alias: &str, emulator_state: EmulatorRunningState| {
            RuntimeInstanceStatus::new(
                alias,
                *issuer.mint_instance_id().expect("instance id").transport(),
                false,
                0,
                false,
                false,
                false,
            )
            .expect("instance status")
            .with_emulator_state(emulator_state)
        };
        let cases = [
            (
                instance(
                    "neutral.on",
                    EmulatorRunningState::On {
                        observed_at_unix_ms: 1_000,
                    },
                ),
                json!({"state": "on", "observed_at_unix_ms": 1_000}),
            ),
            (
                instance(
                    "neutral.off",
                    EmulatorRunningState::Off {
                        observed_at_unix_ms: 2_000,
                    },
                ),
                json!({"state": "off", "observed_at_unix_ms": 2_000}),
            ),
            (
                instance("neutral.unread", EmulatorRunningState::Unknown),
                json!({"state": "unknown"}),
            ),
        ];
        for (instance, shown) in cases {
            let row = instance_row(&instance, None);
            assert_eq!(row["emulator_state"], shown, "{row}");
        }
    }

    // Workflow #429 R-0b2 (register §1.243): a row shows the activity its status answered, a run
    // with its request and package, a kind without them with neither; an idle row has no member.
    #[test]
    fn r0b2_an_overview_row_shows_the_status_activity_and_an_idle_row_has_no_member() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let instance = || {
            RuntimeInstanceStatus::new(
                "neutral.instance",
                mint_instance(&issuer),
                false,
                0,
                false,
                false,
                false,
            )
            .expect("instance status")
        };
        let request_id = *issuer.mint_request_id().expect("request id").transport();
        let running = instance().with_activity(Some(InstanceActivity {
            kind: InstanceActivityKind::DirectRun,
            request_id: Some(request_id),
            package_id: Some("neutral.package".to_owned()),
            since_unix_ms: 1_000,
        }));
        assert_eq!(
            instance_row(&running, None)["activity"],
            json!({
                "kind": "direct_run",
                "request_id": request_id,
                "package_id": "neutral.package",
                "since_unix_ms": 1_000,
            })
        );
        let reconnecting = instance().with_activity(Some(InstanceActivity {
            kind: InstanceActivityKind::Reconnect,
            request_id: None,
            package_id: None,
            since_unix_ms: 2_000,
        }));
        assert_eq!(
            instance_row(&reconnecting, None)["activity"],
            json!({"kind": "reconnect", "since_unix_ms": 2_000})
        );
        assert_eq!(instance_row(&instance(), None).get("activity"), None);
    }

    // Workflow #526 standby read: a row shows how its instance's standby stands, as the status that asked
    // answers it, and has no member where the status did not ask. The manifest of the program root says
    // whether it may be asked: the last `runtime-client` revision it declares, none without one, without
    // a program root or with a declaration of another schema, and none with the one warning for a manifest
    // that does not read. Asked it is from 53 on, with the rows alone, and by no process that prints for the
    // console. An answer that is too long loses it before every other block of its row. A status that was
    // asked and has none says why in the answer's `standby_unread`, which leaves the answer incomplete.
    #[test]
    fn standby_read_an_overview_row_shows_the_standby_the_status_answered_and_asks_by_the_manifest()
    {
        use actingcommand_contract::{
            InstanceStandby, StandbyPackageSetAside, StandbyPlace, StandbyPlan, StandbyRest,
            StandbyUnread,
        };
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let plain = RuntimeInstanceStatus::new(
            "neutral.instance",
            mint_instance(&issuer),
            false,
            0,
            false,
            false,
            false,
        )
        .expect("instance status");
        assert_eq!(instance_row(&plain, None).get("standby"), None);
        let asked = plain.with_standby(Some(InstanceStandby {
            rest: StandbyRest::Rested {
                place: StandbyPlace::ReturnHome,
            },
            set_aside: Some(StandbyPackageSetAside {
                package_id: "neutral.standby".to_owned(),
                failures: 1,
                until_unix_ms: 5_000,
            }),
            plan: Some(StandbyPlan {
                evaluated_at_unix_ms: 1_000,
                next_work_unix_ms: Some(9_000),
            }),
            device: None,
        }));
        let row = instance_row(&asked, None);
        assert_eq!(
            row["standby"],
            json!({
                "rest": {"state": "rested", "place": {"kind": "return_home"}},
                "set_aside": {"package_id": "neutral.standby", "failures": 1, "until_unix_ms": 5_000},
                "plan": {"evaluated_at_unix_ms": 1_000, "next_work_unix_ms": 9_000},
            })
        );
        let mut answer = json!({"instances": [row]});
        answer["instances"][0]["run"] = json!({"task_id": "neutral.task"});
        answer["instances"][0]["foreground"] = json!({"package": "neutral.application"});
        cut_to_fit(&mut answer, |cut| cut["instances"][0].get("run").is_none());
        assert_eq!(
            answer["truncated"],
            json!(["/instances/0/standby", "/instances/0/run"])
        );
        assert_eq!(answer["instances"][0]["standby_truncated"], json!(true));

        let owner_epoch = *issuer.mint_owner_epoch().expect("owner epoch").transport();
        let status = RuntimeControlPlaneStatus::new(owner_epoch, vec![asked]).expect("a status");
        let mut result = Map::new();
        assert!(!standby_unread(&status, &mut result));
        assert!(result.is_empty(), "the rows have them");
        let status = status.with_standby_unread(StandbyUnread::IdleCheckBusy);
        assert!(
            standby_unread(&status, &mut result),
            "the answer is incomplete"
        );
        assert_eq!(
            Value::Object(result),
            json!({"standby_unread": "idle_check_busy"})
        );
        assert_eq!(
            instance_row(&status.instances()[0], None).get("standby"),
            None
        );

        let base = TempDir::new().expect("tempdir");
        let root = Some(base.path());
        let place = |root| Place {
            root,
            install_root: None,
            state_root: None,
        };
        let mut warnings = Vec::new();
        assert_eq!(client_revision(&place(None), false, &mut warnings), None);
        assert_eq!(client_revision(&place(root), false, &mut warnings), None);
        let manifest = base.path().join("runtime").join("BUILD-MANIFEST.json");
        fs::create_dir_all(manifest.parent().expect("its folder")).expect("make the folder");
        let declares = |schema: &str, max: u64| {
            json!({"interfaces": {"schema_version": schema, "speaks": {"runtime-client": [18, max]}}})
                .to_string()
        };
        for (text, revision) in [
            (declares(INTERFACES_SCHEMA, 52), Some(52)),
            (
                declares(INTERFACES_SCHEMA, STANDBY_REVISION),
                Some(STANDBY_REVISION),
            ),
            (declares("another.schema", STANDBY_REVISION), None),
            ("{}".to_owned(), None),
        ] {
            fs::write(&manifest, &text).expect("the build manifest");
            assert_eq!(
                client_revision(&place(root), false, &mut warnings),
                revision,
                "{text}"
            );
            // The rows' standby is asked from 53 on, for the rows alone, and by no process that prints
            // for the console; the pending move, declared since 25, is asked as before.
            let declared = revision.is_some();
            let standby = revision.is_some_and(|last| last >= 53);
            for (names, for_the_console, expected) in [
                (["instances", "emulator_host"], false, (declared, standby)),
                (["instances", "instances"], false, (false, standby)),
                (["emulator_host", "global_pause"], false, (declared, false)),
                (["instances", "emulator_host"], true, (declared, false)),
                (["global_pause", "run_window"], false, (false, false)),
            ] {
                let sections = Sections::parse(names).expect("blocks by name");
                let asks = status_asks(sections, for_the_console, &place(root), &mut warnings);
                assert_eq!(
                    (asks.pending_move, asks.standby),
                    expected,
                    "{names:?}, for the console: {for_the_console}: {text}"
                );
            }
        }
        assert!(outcomes(&warnings).is_empty());
        fs::write(&manifest, b"not JSON").expect("the build manifest");
        assert_eq!(client_revision(&place(root), true, &mut warnings), None);
        assert!(outcomes(&warnings).is_empty(), "the install block says it");
        assert_eq!(client_revision(&place(root), false, &mut warnings), None);
        let said = outcomes(&warnings);
        assert!(
            matches!(
                said.as_slice(),
                [warning] if warning.is(ActingctlCode::InstallBuildManifestUnreadable)
            ),
            "{said:?}"
        );
    }

    // Since 0.12.197: `status` shows how the adb gate stands as the Runtime recorded it, each member in
    // its own word, with when that was, and who was refused last as a list, empty where nobody was; a gate
    // that does not answer is shown as that, without a list. An answer that is too long loses the list
    // before anything else, and says so. Without the fact, which is where the adb server is on adb's own
    // port, and with the empty one a start records in place of an earlier one's, there is no block.
    #[test]
    fn the_status_shows_the_adb_gate_as_the_runtime_recorded_it() {
        use std::collections::BTreeMap;
        let recorded = |rows| {
            facts(vec![RuntimeFactRecord {
                scope: RuntimeFactScope::Runtime,
                key: "provider.adb_gate".to_owned(),
                value: FactValue::RecordList(rows),
                observed_at_unix_ms: 2_000,
                source: OriginModule::Runtime,
                ttl_ms: None,
            }])
        };
        let text = |text: &str| FactScalar::String(text.to_owned());
        let stands = BTreeMap::from([
            ("answers".to_owned(), FactScalar::Boolean(true)),
            ("server_port".to_owned(), FactScalar::Integer(25_037)),
            ("mode".to_owned(), text("enforce")),
            ("stand".to_owned(), text("held")),
            (
                "began_at_unix_ms".to_owned(),
                FactScalar::TimestampMs(1_000),
            ),
        ]);
        let mut block = json!({
            "answers": true,
            "server_port": 25_037,
            "mode": "enforce",
            "stand": "held",
            "began_at_unix_ms": 1_000,
            "refused": [],
            "observed_at_unix_ms": 2_000,
        });
        assert_eq!(
            adb_gate_block(&recorded(vec![stands.clone()])),
            Some(block.clone())
        );
        let refused = BTreeMap::from([
            ("program".to_owned(), text("C:/apps/speaker.exe")),
            ("refusal".to_owned(), text("not_listed")),
            ("refused_requests".to_owned(), FactScalar::Integer(7)),
        ]);
        block["refused"] = json!([{
            "program": "C:/apps/speaker.exe",
            "refusal": "not_listed",
            "refused_requests": 7,
        }]);
        assert_eq!(
            adb_gate_block(&recorded(vec![stands, refused])),
            Some(block.clone())
        );
        let mut answer = json!({"adb_gate": block, "host": {"one": 1}});
        cut_to_fit(&mut answer, |cut| cut["adb_gate"].get("refused").is_none());
        assert_eq!(answer["adb_gate"]["refused_truncated"], json!(true));
        assert_eq!(answer["adb_gate"]["mode"], json!("enforce"));
        assert_eq!(answer["host"], json!({"one": 1}));
        assert_eq!(answer["truncated"], json!(["/adb_gate/refused"]));
        let silent = BTreeMap::from([
            ("answers".to_owned(), FactScalar::Boolean(false)),
            ("stand".to_owned(), text("trouble")),
            ("stand_trouble".to_owned(), text("absent")),
        ]);
        assert_eq!(
            adb_gate_block(&recorded(vec![silent])),
            Some(json!({
                "answers": false,
                "stand": "trouble",
                "stand_trouble": "absent",
                "observed_at_unix_ms": 2_000,
            }))
        );
        assert_eq!(adb_gate_block(&recorded(Vec::new())), None);
        assert_eq!(adb_gate_block(&facts(Vec::new())), None);
        assert!(
            Sections::parse(["adb_gate"]).is_some_and(|named| named.contains(Section::AdbGate))
        );
        assert!(overview_fact_prefixes().contains(&"provider.adb_gate".to_owned()));
    }

    // #285 S12 (contracts/runtime-fact-store.md, `host.storage`): `status` shows the last reading of how
    // much is stored as the Runtime recorded it, with the time it was made, never the earlier readings
    // behind it; the two numbers no build records yet are `null`. It is a few numbers that no budget
    // cuts. A Runtime that made no reading, or that is older than the watch, has no fact and so no
    // block, and every other block is as before.
    #[test]
    fn s12_l1_the_status_shows_the_last_reading_of_what_is_stored() {
        let recorded = |value| {
            facts(vec![RuntimeFactRecord {
                scope: RuntimeFactScope::Runtime,
                key: "host.storage".to_owned(),
                value,
                observed_at_unix_ms: 9_000,
                source: OriginModule::Runtime,
                ttl_ms: None,
            }])
        };
        let reading = BTreeMap::from([
            ("free_bytes".to_owned(), FactScalar::Integer(4_096)),
            ("database_bytes".to_owned(), FactScalar::Integer(1_024)),
            ("growth_bytes_per_day".to_owned(), FactScalar::Integer(-512)),
            (
                "free_low_since_unix_ms".to_owned(),
                FactScalar::TimestampMs(8_000),
            ),
        ]);
        let earlier = BTreeMap::from([
            ("at_unix_ms".to_owned(), FactScalar::TimestampMs(1_000)),
            ("database_bytes".to_owned(), FactScalar::Integer(1_536)),
        ]);
        let block = json!({
            "free_bytes": 4_096,
            "database_bytes": 1_024,
            "growth_bytes_per_day": -512,
            "free_low_since_unix_ms": 8_000,
            "archive_bytes": null,
            "migration_peak_bytes": null,
            "observed_at_unix_ms": 9_000,
        });
        assert_eq!(
            storage_block(&recorded(FactValue::RecordList(vec![reading, earlier]))),
            Some(block.clone())
        );
        for (case, unreadable) in [
            ("no fact", facts(Vec::new())),
            ("an empty list", recorded(FactValue::RecordList(Vec::new()))),
            ("another shape", recorded(FactValue::Integer(1))),
        ] {
            assert_eq!(storage_block(&unreadable), None, "{case}");
        }

        let mut answer = json!({"storage": block, "host": {"one": 1}});
        cut_to_fit(&mut answer, |_| false);
        assert_eq!(answer["truncated"], json!(["/host"]));
        assert_eq!(answer["storage"]["free_bytes"], json!(4_096));
        assert!(Sections::parse(["storage"]).is_some_and(|named| named.contains(Section::Storage)));
        assert!(overview_fact_prefixes().contains(&"host.storage".to_owned()));
    }

    /// The four self-check facts one recorded open of `entry` leaves for its instance, as the
    /// Runtime writes them (Workflow #317 sc1): the status as text, the generation and the
    /// check time as integers, the selected backend as text.
    fn selfcheck_facts(
        instance_id: InstanceId,
        entry: &str,
        status: &str,
        checked_at_unix_ms: u64,
    ) -> Vec<RuntimeFactRecord> {
        let record = |suffix: &str, value: FactValue| RuntimeFactRecord {
            scope: RuntimeFactScope::Instance { instance_id },
            key: format!("backend.selfcheck.{entry}.{suffix}"),
            value,
            observed_at_unix_ms: checked_at_unix_ms,
            source: OriginModule::Capture,
            ttl_ms: None,
        };
        let at = i64::try_from(checked_at_unix_ms).expect("check time");
        vec![
            record("status", FactValue::String(status.to_owned())),
            record("generation", FactValue::Integer(1)),
            record("selected", FactValue::String("neutral_backend".to_owned())),
            record("checked_at_unix_ms", FactValue::Integer(at)),
        ]
    }

    fn mint_instance(issuer: &IdentifierIssuer) -> InstanceId {
        *issuer.mint_instance_id().expect("instance id").transport()
    }

    // #411 A7 (register §1.98 A7-1; the 10-18 self-check): the row shows each entry the
    // instance's facts hold with its status verbatim and the time of that check: the capture
    // open failed, the input passed. Another instance's facts are not its own, and an instance
    // whose facts hold no self-check shows an empty object.
    #[test]
    fn a7_the_overview_row_shows_a_failed_capture_self_check_with_its_time() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let (checked, other, unchecked) = (
            mint_instance(&issuer),
            mint_instance(&issuer),
            mint_instance(&issuer),
        );
        let mut records = selfcheck_facts(checked, "capture", "failed", 1_000);
        records.extend(selfcheck_facts(checked, "input", "passed", 1_000));
        records.extend(selfcheck_facts(other, "capture", "passed", 900));
        let snapshot = facts(records);

        assert_eq!(
            backend_selfcheck(&snapshot, checked),
            json!({
                "capture": {"status": "failed", "checked_at_unix_ms": 1_000},
                "input": {"status": "passed", "checked_at_unix_ms": 1_000},
            })
        );
        assert_eq!(backend_selfcheck(&snapshot, unchecked), json!({}));
    }

    // #411 A7 (register §1.98 A7-1): the row only reads the facts, which every recorded open
    // replaces: after the failed capture open the row shows `failed`, and after the next passing
    // one, `passed` with that check's time.
    #[test]
    fn a7_a_passing_self_check_after_it_shows_passed() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let instance = mint_instance(&issuer);

        let failed = facts(selfcheck_facts(instance, "capture", "failed", 1_000));
        assert_eq!(
            backend_selfcheck(&failed, instance),
            json!({"capture": {"status": "failed", "checked_at_unix_ms": 1_000}})
        );
        let passed = facts(selfcheck_facts(instance, "capture", "passed", 2_000));
        assert_eq!(
            backend_selfcheck(&passed, instance),
            json!({"capture": {"status": "passed", "checked_at_unix_ms": 2_000}})
        );
    }

    // Workflow #434 LAB-7 (what actingctl's retired overview foreground parity gate held, Workflow
    // #389 MCP-5b, command table §4.6, D10): the row's `foreground` is the instance's own program
    // fact `application.foreground`, the package the Runtime last recorded with the time
    // it was observed; another instance's fact is not its own, an instance without the fact has
    // no block, and a value that is not text is none.
    #[test]
    fn lab7_an_overview_row_shows_the_foreground_its_instance_last_reported() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let (reported, other, silent) = (
            mint_instance(&issuer),
            mint_instance(&issuer),
            mint_instance(&issuer),
        );
        let record = |instance_id: InstanceId, value: FactValue, at: u64| RuntimeFactRecord {
            scope: RuntimeFactScope::Instance { instance_id },
            key: APPLICATION_FOREGROUND_FACT_KEY.to_owned(),
            value,
            observed_at_unix_ms: at,
            source: OriginModule::Runtime,
            ttl_ms: None,
        };
        let snapshot = facts(vec![
            record(other, FactValue::String("neutral.other".to_owned()), 900),
            record(
                reported,
                FactValue::String("neutral.package".to_owned()),
                1_000,
            ),
        ]);
        assert_eq!(
            foreground(&snapshot, reported),
            Some(json!({"package": "neutral.package", "observed_at_unix_ms": 1_000}))
        );
        assert_eq!(
            foreground(&snapshot, other),
            Some(json!({"package": "neutral.other", "observed_at_unix_ms": 900}))
        );
        assert_eq!(foreground(&snapshot, silent), None);
        let not_text = facts(vec![record(reported, FactValue::Integer(1), 1_000)]);
        assert_eq!(foreground(&not_text, reported), None);
    }

    // Workflow #386 SR-6b, MCP-19b (apps key 81; register §1.144 M19B-3; scheduling model §8.2
    // item 4): an instance row whose instance the latest evaluation decided for shows that
    // instance's not-running row verbatim, and a row the answer has no entry for has none. A read
    // that failed is one warning (the client's failure), the overview is incomplete, and no row
    // has the member.
    #[test]
    fn mcp19b_each_overview_row_shows_its_not_running_row() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let (first, second) = (mint_instance(&issuer), mint_instance(&issuer));
        let rows = || {
            Value::Array(
                [("neutral.first", first), ("neutral.second", second)]
                    .into_iter()
                    .map(|(alias, instance_id)| {
                        let status = RuntimeInstanceStatus::new(
                            alias,
                            instance_id,
                            false,
                            0,
                            false,
                            false,
                            false,
                        )
                        .expect("instance status");
                        instance_row(&status, None)
                    })
                    .collect(),
            )
        };
        let held = ScheduleExplanationNotRunning {
            task_id: Some("fixture.slot".to_owned()),
            why: Outcome::relayed("dispatch_instance_held"),
            next_wake_unix_ms: None,
            since_unix_ms: 1_700_000_000_000,
        };
        let explanation = RuntimeScheduleExplanation {
            evaluated_at_unix_ms: Some(1_700_000_060_000),
            catalog_hash: Some(format!("sha256:{}", "0".repeat(64))),
            instances: vec![ScheduleExplanationInstance {
                instance_alias: "neutral.first".to_owned(),
                next_wake_unix_ms: Some(1_700_003_600_000),
                selected: None,
                not_running: held.clone(),
                candidates: Vec::new(),
                candidates_total: 0,
            }],
            paused_tasks: None,
        };

        let mut answered = rows();
        let (mut warnings, mut incomplete) = (Vec::new(), false);
        not_running_rows(
            &mut answered,
            Ok(explanation),
            &mut warnings,
            &mut incomplete,
        );
        assert_eq!(answered[0]["not_running"], json!(held), "{answered}");
        assert_eq!(
            answered[1].get("not_running"),
            None,
            "the second instance has no entry: {answered}"
        );
        assert!(
            warnings.is_empty() && !incomplete,
            "a read that answered warns nothing"
        );

        let Err(error) = RuntimeClient::connect(crate::front::client_config("")) else {
            panic!("a client without a state root is refused before any I/O");
        };
        let mut unread = rows();
        let (mut warnings, mut incomplete) = (Vec::new(), false);
        not_running_rows(
            &mut unread,
            Err(error.clone()),
            &mut warnings,
            &mut incomplete,
        );
        assert!(incomplete, "a failed read marks the overview incomplete");
        assert!(
            matches!(
                warnings.as_slice(),
                [Warning::Runtime(warned)] if warned.outcome() == error.outcome()
            ),
            "one warning, the client's failure"
        );
        for row in unread.as_array().expect("instance rows") {
            assert_eq!(row.get("not_running"), None, "{unread}");
        }
    }

    // Workflow #469 D4a (0.12.62; register §1.400; the owner's approval on board #469):
    // `call_budget_exhausted` is a warning. Where the overview writes it (a block, and the
    // not-running rows, whose read the call budget left no time to start), it stands beside the
    // overview's successful line: the line keeps `runtime_overview_reported`, exits 0 and has no
    // developer line, so the Lab's MCP answers it with `isError` false, and each warning's envelope
    // says `warning`.
    #[test]
    fn d4a_a_spent_call_budget_is_a_warning_beside_a_successful_answer() {
        let spent = ActingctlCode::CallBudgetExhausted;
        let warning_word = Category::Warning.as_str();
        let mut result = Map::new();
        let mut warnings = Vec::new();
        budget_skipped(&mut result, Section::Performance, &mut warnings);
        let mut rows = json!([{"alias": "neutral"}]);
        not_running_skipped(&mut rows, &mut warnings);
        let written = outcomes(&warnings);
        assert_eq!(written.len(), 2, "{written:?}");
        for warning in &written {
            assert!(warning.is(spent), "{warning:?}");
            assert_eq!(warning.category(), Category::Warning, "{warning:?}");
        }
        result.insert(
            "warnings".to_owned(),
            Value::Array(
                written
                    .iter()
                    .map(|warning| cli_line::warning_value(warning, Detail::Full))
                    .collect(),
            ),
        );
        let exit = cli_line::success(
            result,
            &Outcome::new(ActingctlCode::RuntimeOverviewReported),
        );
        assert_eq!(exit.code, 0);
        assert!(exit.developer.is_none(), "a success has no developer line");
        let line = exit.line.expect("the line encodes");
        assert_eq!(
            line["outcome"]["code"],
            ActingctlCode::RuntimeOverviewReported.as_str()
        );
        assert_eq!(line["performance_incomplete"], json!(true), "{line}");
        let shown = line["warnings"].as_array().expect("the warnings");
        assert_eq!(shown.len(), 2, "{line}");
        for warning in shown {
            assert_eq!(warning["outcome"]["code"], spent.as_str(), "{line}");
            assert_eq!(warning["outcome"]["category"], warning_word, "{line}");
        }
    }
}
