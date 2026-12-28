// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl packs` (Workflow #389 MCP-11, command table v1.1 §4.12): the packages the selected
//! configuration generation binds, read offline from that `actingd.config.json` (ruling Q2). It
//! sends no Runtime request and writes no ledger record; `source.kind` says the answer comes from
//! the selected generation, which a running actingd may not have loaded yet. Each row carries the
//! package id, its path and its role only (option 丙: no package digest). `ac_packs`
//! (`mcp/packs.rs`) answers the same document through [`read`]. Workflow #378 A5: the CLI line
//! also carries `outcome` (`package_bindings_reported`, or the refusal alone), each warning is
//! `{outcome}`, and a refusal is its outcome. Workflow #357 DB-1 (register §1.65 TB4): when the
//! configuration sets `standard_packs.root`, the answer also lists the tables of each sound game
//! root, as check-config does (`standard_packs.games[].tables`). ROUT-L RL-1c (#411): a
//! composer-mode configuration (a `policy` without `catalog` and `procedure_manifest`) decodes as
//! actingd decodes it, and its installation rows are the procedures the scheduler workbench
//! composes from the games' `schedule.json` for the configured instances, with the same composer.
//! Workflow #429 R-11 (register §1.240): offline, with no interface revision, each composed
//! installation row carries the tasks that run its package (`task_ids`, until SS-7) and whether its
//! package is irreversible as the Runtime derives it from its `control.json` `provides`
//! (`irreversible`). Workflow #477 PC-1 (register §1.438; contracts/pack-catalog.md): the display
//! R-11 read from `ui.json` comes from the game root's `pack-catalog.json`, which replaced it:
//! each sound game root of `standard_packs` carries the file's display part as a client reads it
//! (`ui`, `{groups, packs}`), its `display` and the index both ways (`index`), and each composed
//! row its package's display (`ui`), the game's `display` and its package's business part
//! (`catalog`, `{consumes, produces}`). A game root without the file answers as before; a file
//! whose business part is wrong adds its errors as warnings (`standard_pack_root_invalid`) and
//! changes no row; a display defect is the warning `standard_pack_catalog_display_invalid` and
//! that package shows with its id; a root that still holds `ui.json` gets the warning
//! `standard_pack_ui_retired`, and nothing reads that file. A composed row and a startup row whose
//! control file is read also say the server the package was made on (`server`,
//! `contracts/package-reference.md`, "Self-contained source layout"): shown, compared with nothing.

use crate::budget::{self, Budget, Fitted};
use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem};
use crate::instance_selector::SelectorMiss;
use actingcommand_contract::codes::{ContractCode, SharedCode};
use actingcommand_contract::outcome::{IoOp, Outcome, RawSource};
use actingcommand_contract::{
    BundleIndex, BundleMaintenance, CatalogEntry, CatalogScheduleFacts, DeclaredCapabilities,
    InstalledProcess, IrreversiblePackages, MAX_STANDARD_PACK_CATALOG_BYTES,
    MAX_STANDARD_PACK_SCHEDULE_BYTES, ProvidedCapability, STANDARD_PACK_BUNDLE_FILE,
    STANDARD_PACK_CATALOG_FILE, STANDARD_PACK_DISPLAY_LAYOUT_FILE, STANDARD_PACK_INTERRUPTS_FILE,
    STANDARD_PACK_NAVIGATION_FILE, STANDARD_PACK_PAGES_FILE, STANDARD_PACK_RETIRED_UI_FILE,
    STANDARD_PACK_SCHEDULE_FILE, STANDARD_PACK_TABLES_DIRECTORY, StandardPackCatalog,
    StandardPackCatalogIndex, StandardPackRegistry, StandardPackRoot, StandardPackRootBytes,
    StandardPackRootIssue, StandardPackTableReport, catalog_display_outcome,
    parse_standard_pack_catalog_with, read_standard_pack_root,
    read_standard_pack_root_with_catalog, read_standard_pack_tables, retired_ui_outcome,
};
use actingcommand_policy::{
    STANDARD_PACK_OPERATION_ID, StandardPackBinding, StandardPackComposeInput,
    StandardPackComposition, StandardPackGameFiles, compose_standard_pack_rules,
    standard_pack_schedule_takes_catalog,
};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const COMMAND: &str = "packs";
const USAGE: &str =
    "usage: actinglab packs [<instance>] [--role procedure|startup|resource_package]";
/// The configuration of an install root without slots, as mcp-serve finds it.
pub const ROOT_CONFIG_FILE: &str = "actingd.config.json";
/// The file of a package that names its `package_id`.
const CONTROL_FILE: &str = "control.json";
/// A procedure binding's `procedure_ref` is this prefix and the package id (M-PKG §4.4).
const PROCEDURE_PACKAGE_PREFIX: &str = "package.";
/// A package's control file is read whole up to this size.
const MAX_CONTROL_BYTES: u64 = 1024 * 1024;

/// Where a configuration binds a package (command table §4.12, roles). The recognition
/// maintenance binding comes with D2-S2. Workflow #373 NAV-3a (M-373 §4.3): prerequisite and
/// return-home packages are no configuration bindings any more (the standard-pack registry
/// holds them), so the roles `prerequisite` and `return_home` are gone with their keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// `policy.procedure_manifest[]`: installation level.
    Procedure,
    /// `instances[].startup_package`: per instance.
    Startup,
    /// `instances[].resource_package`: per instance, path only.
    ResourcePackage,
}

impl Role {
    pub const ALL: [Self; 3] = [Self::Procedure, Self::Startup, Self::ResourcePackage];

    /// The role a `--role` flag or `role` argument names.
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_value(Value::String(text.to_owned())).ok()
    }
}

/// What one call asks for: one instance (alias, instance_id or ADB port, as the configuration
/// names them) or every one, and one role or every one.
#[derive(Default)]
pub struct Query<'a> {
    pub instance: Option<&'a str>,
    pub role: Option<Role>,
}

/// The answer of `actingctl packs` and the `result` of `ac_packs`.
#[derive(Serialize)]
pub struct Packs {
    source: Source,
    instances: Vec<InstanceRow>,
    installation: Vec<InstallationRow>,
    /// Workflow #357 DB-1 (register §1.65 TB4): present when the configuration sets
    /// `standard_packs.root`.
    #[serde(skip_serializing_if = "Option::is_none")]
    standard_packs: Option<StandardPacksRow>,
}

impl Packs {
    pub const fn source(&self) -> &Source {
        &self.source
    }
}

/// Which configuration the answer read: the selected generation.
#[derive(Serialize)]
pub struct Source {
    kind: SourceKind,
    config: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum SourceKind {
    SelectedConfig,
}

#[derive(Serialize)]
struct InstanceRow {
    alias: String,
    instance_id: String,
    packs: Vec<PackRow>,
}

#[derive(Serialize)]
struct PackRow {
    role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    package_id: Option<String>,
    /// The server a startup package directory's control file says it was made on.
    #[serde(skip_serializing_if = "Option::is_none")]
    server: Option<String>,
    path: String,
    readable: bool,
}

/// Workflow #357 DB-1 (register §1.65 TB4): the configured standard-pack root and, per sound
/// game root, its tables as check-config lists them. Per game, not per instance: neither
/// `instance` nor `role` narrows it.
#[derive(Serialize)]
struct StandardPacksRow {
    root: String,
    games: Vec<StandardPackGameRow>,
}

#[derive(Serialize)]
struct StandardPackGameRow {
    game: String,
    tables: Vec<StandardPackTableReport>,
    /// Workflow #477 PC-1: the display part of the root's `pack-catalog.json` as a client reads
    /// it, `{groups, packs}` ([`StandardPackCatalog::ui`]), when the file's business part keeps
    /// every rule (R-11's `ui.json`, as written, before it).
    #[serde(skip_serializing_if = "Option::is_none")]
    ui: Option<Value>,
    /// PC-1: that file's `display`, when it declares one that keeps every rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    display: Option<Value>,
    /// PC-1: the index both ways of that file, computed when it is read, never stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<StandardPackCatalogIndex>,
}

/// A binding of the installation. `readable` is present exactly when `path` is. R-11: a composed
/// row (composer mode) also carries `server`, `task_ids` and, when they are known, `irreversible`,
/// `ui` and `display` (Workflow #477 PC-1: from `pack-catalog.json`) and (PC-1) `catalog`; a
/// configured binding (catalog mode) carries none of them.
#[derive(Serialize)]
struct InstallationRow {
    role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    package_id: Option<String>,
    /// The server the package was made on, as its game's `bundle.json` holds it from the package's
    /// control file.
    #[serde(skip_serializing_if = "Option::is_none")]
    server: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    readable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    procedure_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    operation_id: Option<String>,
    scheduled: bool,
    /// R-11: the composed tasks that run the package, in id order (until SS-7's schedule view).
    #[serde(skip_serializing_if = "Option::is_none")]
    task_ids: Option<Vec<String>>,
    /// R-11: whether the package is irreversible as the Runtime derives it; absent when its
    /// `control.json` cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    irreversible: Option<bool>,
    /// R-11: the package's display, as written; Workflow #477 PC-1: its entry's display members
    /// in its game's `pack-catalog.json` when they keep every rule (the contract's
    /// `CatalogEntry::display`).
    #[serde(skip_serializing_if = "Option::is_none")]
    ui: Option<Value>,
    /// R-11: its game's `display`, as written; PC-1: of its game's `pack-catalog.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    display: Option<Value>,
    /// PC-1: the package's business part, `{consumes, produces}`, as its entry of its game's
    /// `pack-catalog.json` declares it; Workflow #477 CV-1: of a version 2 file, in full, as the
    /// file writes it (`CatalogEntry::business_document`).
    #[serde(skip_serializing_if = "Option::is_none")]
    catalog: Option<Value>,
}

pub struct Answer {
    packs: Packs,
    /// Each warning once: `package_binding_unreadable {path, alias?}`.
    warnings: Vec<Outcome>,
}

impl Answer {
    pub const fn packs(&self) -> &Packs {
        &self.packs
    }

    pub fn warnings(&self) -> &[Outcome] {
        &self.warnings
    }

    /// What the CLI prints beside its `outcome`, and what `ac_packs` exports when its answer is
    /// over the output budget: the answer with its warnings, each `{outcome}` as the side's
    /// `warning` renders it, as a top-level member present only when there are some (command
    /// table D3).
    pub fn document(
        &self,
        warning: impl Fn(&Outcome) -> Value,
    ) -> Result<Map<String, Value>, serde_json::Error> {
        let mut document = cli_line::members(serde_json::to_value(&self.packs)?, "packs");
        if !self.warnings.is_empty() {
            document.insert(
                "warnings".to_owned(),
                Value::Array(self.warnings.iter().map(warning).collect()),
            );
        }
        Ok(document)
    }

    /// Workflow #434 LAB-5D (moved unchanged from MCP's `ac_packs`): the answer within `budget`.
    /// The bindings, the document without its `warnings` (which the caller gives beside it),
    /// when there is no budget, when the budget takes them or for a caller with no export.
    /// Otherwise the whole document, its warnings included, each as `warning` renders it
    /// ([`Self::document`]), written through the caller's export as the reads that export write
    /// theirs ([`budget::write_bytes`]), and answered as `{source, export}`
    /// ([`budget::exported_header`]) with `answer_exported` counting the warnings the file holds
    /// (`count`) and naming it (`path`). One that does not encode is `actingctl_output_failed`,
    /// caused by the encoder's failure.
    pub fn within_budget(
        &self,
        budget: Option<&Budget<'_>>,
        warning: &dyn Fn(&Outcome) -> Value,
    ) -> Result<Fitted, Outcome> {
        let result = serde_json::to_value(&self.packs).map_err(|error| output_failed(&error))?;
        let Some(export) = budget::export_for(budget, &result) else {
            return Ok(Fitted::whole(result));
        };
        let document = self
            .document(warning)
            .map_err(|error| output_failed(&error))?;
        let bytes =
            serde_json::to_vec(&Value::Object(document)).map_err(|error| output_failed(&error))?;
        let reference = budget::write_bytes(export, &bytes)?;
        let note = Outcome::new(ActingctlCode::AnswerExported).count(self.warnings.len());
        Ok(budget::exported_header(
            &result,
            &EXPORTED_HEADER,
            reference,
            note,
        ))
    }
}

/// The members an answer written whole to its caller's export keeps beside `export` (Workflow
/// #434 LAB-5D: moved from MCP's `ac_packs`).
const EXPORTED_HEADER: [&str; 1] = ["source"];

/// `actingctl_output_failed`, caused by the encoder's failure (`foreign_data_error`).
fn output_failed(error: &serde_json::Error) -> Outcome {
    Outcome::new(ActingctlCode::ActingctlOutputFailed).caused_by(
        Outcome::new(ContractCode::ForeignDataError)
            .raw_source(RawSource::Json)
            .raw_text(error.to_string()),
    )
}

/// A refusal of `packs` as its outcome (Workflow #378 A5): the code with its values (a
/// configuration's `path`, a selector's `instance_selector`, a flag's `argument`) and the
/// failure beneath it as its cause.
#[derive(Debug)]
pub struct PacksError(Outcome);

impl PacksError {
    fn usage(argument: impl AsRef<OsStr>, problem: ArgumentProblem) -> Self {
        Self(
            Outcome::new(ActingctlCode::ActingctlUsageInvalid)
                .argument(argument.as_ref().to_string_lossy())
                .argument_problem(problem),
        )
    }

    /// The refusal's outcome.
    pub fn outcome(&self) -> Outcome {
        self.0.clone()
    }
}

impl fmt::Display for PacksError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The parts of `actingd.config.json` this command reads; every other member is left unread.
#[derive(Deserialize)]
struct ConfigFile {
    instances: Vec<InstanceEntry>,
    #[serde(default)]
    policy: Option<PolicySection>,
    /// Workflow #357 DB-1: the standard-pack root (Workflow #373 NAV-6).
    #[serde(default)]
    standard_packs: Option<StandardPacksSection>,
}

#[derive(Deserialize)]
struct StandardPacksSection {
    root: PathBuf,
}

#[derive(Deserialize)]
struct InstanceEntry {
    alias: String,
    instance_id: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    startup_package: Option<StartupEntry>,
    #[serde(default)]
    resource_package: Option<PathBuf>,
}

#[derive(Deserialize)]
struct StartupEntry {
    package: PathBuf,
}

/// ROUT-L RL-1c (#411): decoded as actingd's `config.rs` decodes it since RL-1b: `catalog`,
/// `catalog_approval_ids` and `procedure_manifest` may be absent (composer mode).
#[derive(Deserialize)]
struct PolicySection {
    #[serde(default)]
    procedure_manifest: Vec<ProcedureEntry>,
    /// Whether the policy names a catalog; only its presence is read.
    #[serde(default)]
    catalog: Option<IgnoredAny>,
    /// The instances the composer binds (composer mode).
    #[serde(default)]
    facts: Option<FactsSection>,
}

impl PolicySection {
    /// Composer mode: no catalog and no procedure binding, so the scheduler workbench composes
    /// the rules and their procedures. A file that binds procedures lists them as configured.
    fn composer_mode(&self) -> bool {
        self.catalog.is_none() && self.procedure_manifest.is_empty()
    }
}

/// `policy.facts`: only its instances are read.
#[derive(Deserialize)]
struct FactsSection {
    #[serde(default)]
    instances: Vec<FactsInstance>,
}

/// One instance of `policy.facts.instances`: the alias the composer binds to its game and
/// server.
#[derive(Deserialize)]
struct FactsInstance {
    instance_id: String,
    game_id: String,
    server_id: String,
}

#[derive(Deserialize)]
struct ProcedureEntry {
    procedure_ref: String,
    operation_id: String,
    #[serde(default)]
    scheduled_execution: Option<ScheduledExecution>,
}

#[derive(Deserialize)]
struct ScheduledExecution {
    #[serde(default)]
    package_path: Option<PathBuf>,
}

/// A package's control file, for its `package_id` and the server it was made on.
#[derive(Deserialize)]
struct ControlFile {
    package_id: String,
    /// Any value: one that is no text is not shown, and its package is listed all the same (its
    /// admission refuses it, not this listing).
    #[serde(default)]
    server: Option<Value>,
}

/// R-11: a package's control file, for its `provides` (contracts/remedies.md §2.2); every other
/// member is left unread, each entry closed as the Runtime reads it.
#[derive(Deserialize)]
struct ControlProvides {
    #[serde(default)]
    provides: Option<Vec<ProvidedCapability>>,
}

/// Reads the selected configuration `config` (through `installation`'s checked read when there
/// is an install selection, as actingd does) and lists its package bindings. A configuration
/// that cannot be read is `config_read_failed`, one that does not decode `config_decode_failed`
/// (ruling Q6), each with the configuration's `path` and the failure beneath it as its cause.
pub fn read(
    installation: Option<&InstalledProcess>,
    config: &Path,
    query: &Query<'_>,
) -> Result<Answer, PacksError> {
    read_answer(installation, config, query, false)
}

/// Workflow #357 DB-1 (register §1.65 TB4): [`read`] for `actingctl packs` and `ac_packs`, which
/// also list the tables of the configured standard-pack root (`standard_packs`). Only these two
/// read the tables: other readers of the bindings (the overview) do not. ROUT-L RL-1c: only these
/// two compose a composer-mode configuration's procedures (the installation rows); the overview
/// reads the instances' bindings only.
pub fn read_with_tables(
    installation: Option<&InstalledProcess>,
    config: &Path,
    query: &Query<'_>,
) -> Result<Answer, PacksError> {
    read_answer(installation, config, query, true)
}

/// #463 S2-1b: the game and server the selected configuration `config` binds one instance to, for
/// actinglab's `record ready` and `record stop` in an installation: the configured instance
/// `selector` names (its alias, `instance_id` or ADB port, as [`read`] selects one) and the row of
/// `policy.facts.instances` whose `instance_id` is its alias, the place the Runtime's scheduler
/// workbench reads them from. `None` when no configured instance answers the selector, or no row
/// binds the one that does. The configuration is read and decoded as [`read`] reads it (by the
/// one function both call), and refused as it refuses one that cannot be; nothing else of it is
/// kept.
pub fn instance_binding(
    installation: Option<&InstalledProcess>,
    config: &Path,
    selector: &str,
) -> Result<Option<StandardPackBinding>, PacksError> {
    let (_, file) = read_config(installation, config)?;
    let Ok(instance) = select(&file.instances, selector) else {
        return Ok(None);
    };
    Ok(file
        .policy
        .iter()
        .filter_map(|policy| policy.facts.as_ref())
        .flat_map(|facts| &facts.instances)
        .find(|row| row.instance_id == instance.alias)
        .map(|row| StandardPackBinding {
            game_id: row.game_id.clone(),
            server_id: row.server_id.clone(),
        }))
}

/// Workflow #526 standby: what the selected configuration says of the standard packs, for the row
/// `standby`: their root, a relative one below the configuration's folder, and by the alias of an
/// instance the game and the server it is bound to (`policy.facts.instances`, as
/// [`instance_binding`] reads one).
pub struct StandardPackSources {
    pub root: Option<PathBuf>,
    pub bindings: BTreeMap<String, StandardPackBinding>,
}

/// [`StandardPackSources`] of the configuration the install root `root` selects now
/// ([`selected_config`]), read and refused as [`read`] reads and refuses it.
pub fn standard_pack_sources(root: Option<&Path>) -> Result<StandardPackSources, PacksError> {
    let (installation, config) = selected_config(root)?;
    let (config, file) = read_config(installation.as_ref(), &config)?;
    let rows = Rows {
        base: config.parent().map(Path::to_path_buf).unwrap_or_default(),
        role: None,
        warnings: Vec::new(),
    };
    Ok(StandardPackSources {
        root: file
            .standard_packs
            .as_ref()
            .map(|section| rows.resolve(&section.root)),
        bindings: file
            .policy
            .iter()
            .filter_map(|policy| policy.facts.as_ref())
            .flat_map(|facts| &facts.instances)
            .map(|row| {
                let binding = StandardPackBinding {
                    game_id: row.game_id.clone(),
                    server_id: row.server_id.clone(),
                };
                (row.instance_id.clone(), binding)
            })
            .collect(),
    })
}

fn read_answer(
    installation: Option<&InstalledProcess>,
    config: &Path,
    query: &Query<'_>,
    tables: bool,
) -> Result<Answer, PacksError> {
    let (config, file) = read_config(installation, config)?;
    let selected = match query.instance {
        Some(selector) => vec![select(&file.instances, selector)?],
        None => file.instances.iter().collect(),
    };
    let mut rows = Rows {
        base: config.parent().map(Path::to_path_buf).unwrap_or_default(),
        role: query.role,
        warnings: Vec::new(),
    };
    let instances = selected
        .into_iter()
        .map(|instance| rows.instance(instance))
        .collect();
    let installation = rows.installation(&file, tables);
    let standard_packs = match &file.standard_packs {
        Some(section) if tables => Some(rows.standard_packs(&section.root, system_unix_ms()?)),
        _ => None,
    };
    Ok(Answer {
        packs: Packs {
            source: Source {
                kind: SourceKind::SelectedConfig,
                config: config.display().to_string(),
            },
            instances,
            installation,
            standard_packs,
        },
        warnings: rows.warnings,
    })
}

/// The selected configuration `config`, made absolute, and the parts of it this module reads
/// ([`ConfigFile`]): read through `installation`'s checked read when there is an install
/// selection, as actingd reads it. A configuration that cannot be read is `config_read_failed`,
/// one that does not decode `config_decode_failed` (ruling Q6), each with the configuration's
/// `path` and the failure beneath it as its cause.
fn read_config(
    installation: Option<&InstalledProcess>,
    config: &Path,
) -> Result<(PathBuf, ConfigFile), PacksError> {
    let unreadable = |path: &Path, cause: Outcome| {
        PacksError(
            Outcome::new(SharedCode::ConfigReadFailed)
                .path(path)
                .caused_by(cause),
        )
    };
    let config = std::path::absolute(config)
        .map_err(|error| unreadable(config, Outcome::from_io_error(&error, IoOp::Absolute)))?;
    let bytes = match installation {
        Some(selected) => selected
            .config_bytes()
            .map_err(|error| unreadable(&config, Outcome::new(error.code())))?,
        None => fs::read(&config)
            .map_err(|error| unreadable(&config, Outcome::from_io_error(&error, IoOp::Read)))?,
    };
    let file = serde_json::from_slice::<ConfigFile>(&bytes).map_err(|error| {
        PacksError(
            Outcome::new(SharedCode::ConfigDecodeFailed)
                .path(&config)
                .caused_by(
                    Outcome::new(ContractCode::ForeignDataError)
                        .raw_source(RawSource::Json)
                        .raw_text(error.to_string()),
                ),
        )
    })?;
    Ok((config, file))
}

/// The system clock in Unix milliseconds; a clock before 1970 is `system_clock_invalid`.
fn system_unix_ms() -> Result<u64, PacksError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .ok_or_else(|| PacksError(Outcome::new(SharedCode::SystemClockInvalid)))
}

/// The configured instance a selector names by alias, instance_id or ADB port; else
/// `instance_unknown` or `instance_ambiguous` with the selector.
fn select<'c>(
    instances: &'c [InstanceEntry],
    selector: &str,
) -> Result<&'c InstanceEntry, PacksError> {
    let port = selector.parse::<u16>().ok();
    let mut matching = instances.iter().filter(|instance| {
        instance.alias == selector
            || instance.instance_id == selector
            || port.is_some_and(|port| instance.port == Some(port))
    });
    let selected = matching
        .next()
        .ok_or_else(|| PacksError(SelectorMiss::Unknown.outcome(selector)))?;
    if matching.next().is_some() {
        return Err(PacksError(SelectorMiss::Ambiguous.outcome(selector)));
    }
    Ok(selected)
}

struct Rows {
    /// The configuration's folder: relative paths resolve against it, as actingd's do.
    base: PathBuf,
    role: Option<Role>,
    warnings: Vec<Outcome>,
}

impl Rows {
    fn wants(&self, role: Role) -> bool {
        self.role.is_none_or(|wanted| wanted == role)
    }

    /// The absolute path a configured path names: a relative one resolves against the
    /// configuration's folder, one component at a time.
    fn resolve(&self, configured: &Path) -> PathBuf {
        if configured.is_absolute() {
            return configured.to_path_buf();
        }
        let mut path = self.base.clone();
        for component in configured.components() {
            path.push(component);
        }
        path
    }

    /// Records a warning once.
    fn warn(&mut self, warning: Outcome) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// Records a bound path that does not exist or cannot be read: the path, and the instance
    /// that binds it (`alias`) unless the installation does.
    fn unreadable(&mut self, path: &Path, alias: Option<&str>) {
        let warning = Outcome::new(ActingctlCode::PackageBindingUnreadable).path(path);
        self.warn(match alias {
            Some(alias) => warning.alias(alias),
            None => warning,
        });
    }

    /// Workflow #477 PC-1: a root file of a game root that is there and cannot be read:
    /// `package_binding_unreadable` with its path and the OS error beneath it.
    fn unreadable_file(&mut self, path: &Path, error: &std::io::Error) {
        self.warn(
            Outcome::new(ActingctlCode::PackageBindingUnreadable)
                .path(path)
                .caused_by(Outcome::from_io_error(error, IoOp::Read)),
        );
    }

    fn instance(&mut self, instance: &InstanceEntry) -> InstanceRow {
        let mut packs = Vec::new();
        if self.wants(Role::Startup)
            && let Some(startup) = &instance.startup_package
        {
            let path = self.resolve(&startup.package);
            let control = startup_control(&path);
            let readable = match path_kind(&path) {
                PathKind::Directory => control.is_some(),
                PathKind::File => true,
                PathKind::Unreadable => false,
            };
            if !readable {
                self.unreadable(&path, Some(&instance.alias));
            }
            let (package_id, server) = control.map_or((None, None), |control| {
                (Some(control.package_id), control.server)
            });
            packs.push(PackRow {
                role: Role::Startup,
                package_id,
                server: server.as_ref().and_then(Value::as_str).map(str::to_owned),
                path: path.display().to_string(),
                readable,
            });
        }
        if self.wants(Role::ResourcePackage)
            && let Some(resource) = &instance.resource_package
        {
            let path = self.resolve(resource);
            let readable = !matches!(path_kind(&path), PathKind::Unreadable);
            if !readable {
                self.unreadable(&path, Some(&instance.alias));
            }
            packs.push(PackRow {
                role: Role::ResourcePackage,
                package_id: None,
                server: None,
                path: path.display().to_string(),
                readable,
            });
        }
        InstanceRow {
            alias: instance.alias.clone(),
            instance_id: instance.instance_id.clone(),
            packs,
        }
    }

    /// A bound path of the installation as `(path, readable)`.
    fn installation_path(&mut self, configured: &Path) -> (String, bool) {
        let path = self.resolve(configured);
        let readable = !matches!(path_kind(&path), PathKind::Unreadable);
        if !readable {
            self.unreadable(&path, None);
        }
        (path.display().to_string(), readable)
    }

    /// The installation rows: the configured procedure bindings, or (ROUT-L RL-1c) in composer
    /// mode, when `compose`, the procedures the composition of the games in use names.
    fn installation(&mut self, file: &ConfigFile, compose: bool) -> Vec<InstallationRow> {
        let Some(policy) = file.policy.as_ref().filter(|_| self.wants(Role::Procedure)) else {
            return Vec::new();
        };
        if policy.composer_mode() {
            return match &file.standard_packs {
                Some(section) if compose => self.composed_installation(&section.root, policy),
                _ => Vec::new(),
            };
        }
        let mut rows = Vec::new();
        for binding in &policy.procedure_manifest {
            let bound = binding
                .scheduled_execution
                .as_ref()
                .and_then(|scheduled| scheduled.package_path.as_deref())
                .map(|path| self.installation_path(path));
            rows.push(InstallationRow {
                role: Role::Procedure,
                package_id: binding
                    .procedure_ref
                    .strip_prefix(PROCEDURE_PACKAGE_PREFIX)
                    .filter(|package_id| !package_id.is_empty())
                    .map(str::to_owned),
                server: None,
                readable: bound.as_ref().map(|(_, readable)| *readable),
                path: bound.map(|(path, _)| path),
                procedure_ref: Some(binding.procedure_ref.clone()),
                operation_id: Some(binding.operation_id.clone()),
                scheduled: binding.scheduled_execution.is_some(),
                task_ids: None,
                irreversible: None,
                ui: None,
                display: None,
                catalog: None,
            });
        }
        rows
    }

    /// ROUT-L RL-1c (#411): the installation rows of a composer-mode configuration, one per
    /// procedure the composition names, as actingd's scheduler workbench composes and binds them:
    /// the games of `policy.facts.instances` below the standard-pack root `configured`, read by
    /// the contract crate's one root check, composed by the policy crate's one composer. A row is
    /// the package, its place below the game root as `path` (with `readable`), its
    /// `package.<package_id>` procedure, the Runtime's package operation, and `scheduled`. The
    /// subsystems a `schedule.json` requires are not checked here (check-config checks them
    /// against the Runtime's). Each game root that cannot be read is `package_binding_unreadable`,
    /// each broken root and each refused `schedule.json` is `standard_pack_root_invalid`, and that
    /// game is left out while the others are composed; a composition refused as a whole lists
    /// no row and (Workflow #515 CATALOG-LOUD) is one warning naming no game,
    /// `policy_catalog_compile_failed` caused by the compiler's diagnostics. Workflow #429 R-11: a row also carries the composed tasks that run its package
    /// (`task_ids`, by `procedure_ref`, in id order) and whether the package is irreversible
    /// ([`Rows::irreversible`]). Workflow #477 PC-1: and, when its game root holds a
    /// `pack-catalog.json` whose business part keeps every rule ([`Rows::game_catalog`]), the
    /// package's display (`ui`), the file's `display` and the package's business part (`catalog`).
    fn composed_installation(
        &mut self,
        configured: &Path,
        policy: &PolicySection,
    ) -> Vec<InstallationRow> {
        let root = self.resolve(configured);
        let bound = policy
            .facts
            .iter()
            .flat_map(|facts| &facts.instances)
            .map(|instance| {
                (
                    instance.instance_id.clone(),
                    StandardPackBinding {
                        game_id: instance.game_id.clone(),
                        server_id: instance.server_id.clone(),
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        let games = bound
            .values()
            .map(|binding| binding.game_id.clone())
            .collect::<BTreeSet<_>>();
        let mut read = BTreeMap::new();
        let mut catalogs = BTreeMap::new();
        for game in games {
            let directory = root.join(&game);
            match schedule_game(&directory, &game) {
                Ok(Some(files)) => {
                    // Fix round 1: `schedule.json` is parsed for the catalog's pools only when the
                    // root holds the catalog (this runs on every status read).
                    let facts = if fs::symlink_metadata(directory.join(STANDARD_PACK_CATALOG_FILE))
                        .is_ok()
                    {
                        schedule_facts(files.schedule.as_deref())
                    } else {
                        None
                    };
                    if let Some(catalog) =
                        self.game_catalog(&directory, &game, &files.root.registry, facts.as_ref())
                    {
                        catalogs.insert(game.clone(), catalog);
                    }
                    read.insert(game, files);
                }
                Ok(None) => {}
                Err(problem) => self.warn(problem),
            }
        }
        let mut schedules = read
            .iter()
            .filter_map(|(game, files)| {
                files
                    .schedule
                    .as_deref()
                    .map(|schedule| (game.clone(), schedule))
            })
            .collect::<BTreeMap<_, _>>();
        // Workflow #455 G-R2s (the coordinator's ruling 2 of 11-14): each game's packages read by
        // this crate's own reading of their control files, the composer's required input.
        let mut declared = BTreeMap::new();
        let irreversible = schedules
            .keys()
            .filter_map(|game| {
                read.get(game).map(|files| {
                    (
                        game.clone(),
                        Self::game_irreversibility(&root, game, files, &mut declared),
                    )
                })
            })
            .collect::<BTreeMap<_, _>>();
        let composition = loop {
            let inputs = read
                .iter()
                .filter_map(|(game, files)| {
                    let schedule = schedules.get(game)?;
                    Some((
                        game.clone(),
                        StandardPackGameFiles {
                            schedule,
                            root: &files.root,
                            maintenance: files.maintenance.as_slice(),
                            irreversible: irreversible.get(game)?,
                            catalog: files.catalog.as_deref(),
                        },
                    ))
                })
                .collect::<BTreeMap<_, _>>();
            let failure = match compose_standard_pack_rules(&StandardPackComposeInput {
                instances: &bound,
                games: &inputs,
                subsystems: None,
                catalog_version: 1,
            }) {
                Ok(composition) => break Some(composition),
                Err(failure) => failure,
            };
            let mut refused = BTreeSet::new();
            for issue in failure.issues() {
                // A refused file names its game and the file.
                let Some(game) = &issue.game_id else {
                    continue;
                };
                // Workflow #477 CV-2: a refusal in `pack-catalog.json` names that file.
                let mut warning = Outcome::new(SharedCode::StandardPackRootInvalid)
                    .game(game.as_str())
                    .path(root.join(game).join(issue.issue.file))
                    .standard_pack_problem(issue.issue.problem)
                    .json_pointer(issue.issue.pointer.clone());
                // RL-1c fix 1 (#411 M1): the refused file, by its sha256.
                if let Some(schedule) = schedules.get(game) {
                    warning = warning.actual_digest(format!(
                        "sha256:{:x}",
                        <sha2::Sha256 as sha2::Digest>::digest(schedule)
                    ));
                }
                self.warn(warning);
                refused.insert(game.clone());
            }
            let before = schedules.len();
            schedules.retain(|game, _| !refused.contains(game));
            if schedules.len() == before {
                // Workflow #515 CATALOG-LOUD: a refusal of the composition as a whole is one
                // warning naming no game, `policy_catalog_compile_failed` caused by the compiler's
                // diagnostics with what the composition holds and the bound, as the Runtime and
                // check-config give it (until then one `standard_pack_root_invalid` of each
                // composed game); a round that takes out a game gives none.
                if let Some(refusal) = failure.whole_refusal(bound.len()) {
                    self.warn(refusal);
                }
                break None;
            }
        };
        // R-11: the composed tasks of each procedure, by `procedure_ref`, in id order.
        let mut task_ids = BTreeMap::<&str, BTreeSet<&str>>::new();
        for task in composition
            .iter()
            .flat_map(|composition| &composition.compiled().catalog().tasks.tasks)
        {
            task_ids
                .entry(task.procedure_ref.as_str())
                .or_default()
                .insert(task.id.as_str());
        }
        let rows = composition
            .iter()
            .flat_map(StandardPackComposition::manifest)
            .map(|procedure| {
                let path = root.join(&procedure.game_id).join(&procedure.directory);
                let readable = !matches!(path_kind(&path), PathKind::Unreadable);
                if !readable {
                    self.unreadable(&path, None);
                }
                let catalog = catalogs.get(&procedure.game_id);
                let entry = catalog.and_then(|catalog| catalog.entry(&procedure.package_id));
                InstallationRow {
                    role: Role::Procedure,
                    package_id: Some(procedure.package_id.clone()),
                    server: read
                        .get(&procedure.game_id)
                        .and_then(|files| files.root.registry.get(&procedure.package_id))
                        .map(|entry| entry.server.clone()),
                    path: Some(path.display().to_string()),
                    readable: Some(readable),
                    procedure_ref: Some(procedure.procedure_ref.clone()),
                    operation_id: Some(STANDARD_PACK_OPERATION_ID.to_owned()),
                    scheduled: true,
                    task_ids: Some(
                        task_ids
                            .get(procedure.procedure_ref.as_str())
                            .into_iter()
                            .flatten()
                            .map(|task_id| (*task_id).to_owned())
                            .collect(),
                    ),
                    irreversible: self.irreversible(&path, readable, &declared),
                    ui: entry
                        .and_then(|entry| entry.display.clone())
                        .map(Value::Object),
                    display: catalog.and_then(StandardPackCatalog::display).cloned(),
                    catalog: entry.map(CatalogEntry::business_document),
                }
            })
            .collect::<Vec<_>>();
        // G-R2s: a package of a composed game with no row whose control file could not be read
        // marks every task of its game; its warning is given here, once.
        let listed = composition
            .iter()
            .flat_map(StandardPackComposition::manifest)
            .map(|procedure| root.join(&procedure.game_id).join(&procedure.directory))
            .collect::<BTreeSet<_>>();
        let composed = composition
            .iter()
            .flat_map(StandardPackComposition::games)
            .filter(|game| game.schedule_sha256.is_some())
            .map(|game| root.join(&game.game_id))
            .collect::<Vec<_>>();
        for (path, read) in &declared {
            if let Err(warning) = read
                && !listed.contains(path)
                && composed.iter().any(|game| path.starts_with(game))
            {
                self.warn(warning.clone());
            }
        }
        rows
    }

    /// Workflow #477 PC-1 (register §1.438; contracts/pack-catalog.md): the `pack-catalog.json` of
    /// the game root `directory` of `game`, whose registry is `registry` and whose `schedule.json`
    /// gives `facts` (its pools and, Workflow #477 CV-1, the rules and valuations a version 2 file
    /// is held to; `None`: not judged, that file could not be read), when it holds one whose
    /// business part keeps every rule, read by the contract's [`parse_standard_pack_catalog_with`]. A
    /// file that cannot be read is `package_binding_unreadable` with its path and the OS error
    /// beneath it; each error of a refused one is `standard_pack_root_invalid` (the game, the
    /// file's path, its `standard_pack_problem` and `json_pointer`), and the root and its rows are
    /// then listed as without the file. Each display defect of a file that reads is
    /// `standard_pack_catalog_display_invalid`. A root that still holds `ui.json` gets one
    /// `standard_pack_ui_retired` (the game, the file's path): nothing reads that file. No Runtime
    /// component reads `ui.json`; Workflow #477 CV-2: the Runtime's composer reads
    /// `pack-catalog.json` of a root whose `schedule.json` names `catalog_business`, of no other.
    fn game_catalog(
        &mut self,
        directory: &Path,
        game: &str,
        registry: &StandardPackRegistry,
        facts: Option<&CatalogScheduleFacts>,
    ) -> Option<StandardPackCatalog> {
        let retired = directory.join(STANDARD_PACK_RETIRED_UI_FILE);
        if fs::symlink_metadata(&retired).is_ok() {
            self.warn(retired_ui_outcome(game, &retired));
        }
        let path = directory.join(STANDARD_PACK_CATALOG_FILE);
        let bytes = match read_capped(&path, MAX_STANDARD_PACK_CATALOG_BYTES as u64) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                self.unreadable_file(&path, &error);
                return None;
            }
        };
        match parse_standard_pack_catalog_with(&bytes, game, registry, facts) {
            Ok(catalog) => {
                for issue in catalog.display_issues() {
                    self.warn(catalog_display_outcome(game, &path, issue));
                }
                Some(catalog)
            }
            Err(issues) => {
                for issue in issues {
                    self.warn(root_invalid(game, directory, issue));
                }
                None
            }
        }
    }

    /// Workflow #429 R-11 (register §1.240; `contracts/remedies.md` §2.2, §2.3): whether the
    /// package at `package` is irreversible as the Runtime derives it, that is an entry of its
    /// `control.json` `provides` declares `irreversible: true`; `false` when none does or it
    /// declares no `provides`. `None` when the package's place cannot be read (`readable` false,
    /// already warned), and when its control file cannot be read, is larger than 1 MiB or does
    /// not decode: `package_binding_unreadable` with the control file's path and the failure
    /// beneath it ([`control_provides`]). Workflow #455 G-R2s: the package's own declaration
    /// still (the package's own scope of the word); `declared` holds the control files already
    /// read for the composition's input, each read once.
    fn irreversible(
        &mut self,
        package: &Path,
        readable: bool,
        declared: &BTreeMap<PathBuf, Result<BTreeMap<String, bool>, Outcome>>,
    ) -> Option<bool> {
        if !readable {
            return None;
        }
        let provides = match declared.get(package) {
            Some(read) => read.clone(),
            None => control_provides(package),
        };
        match provides {
            Ok(capabilities) => Some(capabilities.values().any(|marked| *marked)),
            Err(warning) => {
                self.warn(warning);
                None
            }
        }
    }

    /// Workflow #455 G-R2s (register §1.369; `contracts/standard-pack-schedule.md`, "The
    /// irreversible mark", the coordinator's ruling 2 of 11-14): the composer's required input for
    /// the game root `files` of `game` below the standard-pack root `root`: every package its
    /// registry lists, read by this crate's own reading of its `control.json`
    /// ([`control_provides`]; lab-ops does not reach the Runtime's package reader), through the one
    /// copy of the rule ([`IrreversiblePackages::new`]). A package whose control file cannot be
    /// read is passed as one that could not be read (`None`); since Workflow #455 G-R2x (register
    /// §1.499) the composer marks no task by it. Each control file is read once into `declared`;
    /// its warning is given where its row is built, or, for a package without a row, after the
    /// rows.
    fn game_irreversibility(
        root: &Path,
        game: &str,
        files: &ScheduleGame,
        declared: &mut BTreeMap<PathBuf, Result<BTreeMap<String, bool>, Outcome>>,
    ) -> IrreversiblePackages {
        let directory = root.join(game);
        let mut provides = BTreeMap::new();
        for package_id in files.root.registry.package_ids() {
            let capabilities = files.root.registry.get(package_id).and_then(|entry| {
                let path = directory.join(&entry.directory);
                declared
                    .entry(path.clone())
                    .or_insert_with(|| control_provides(&path))
                    .as_ref()
                    .ok()
                    .cloned()
            });
            // G-R2s fix round 3: the remedies are declared in the package's operation, which
            // lab-ops does not read (the contract's limit: the offline rows can mark fewer tasks
            // than the Runtime); its reading of `control.json` gives none. Workflow #500 SV-2
            // (register §1.511): nor does it read the variables, so the rows' composition holds no
            // rule's values to the package's declaration; the Runtime's own composition does.
            // Workflow #482 P: nor the prerequisite: the rows answer no classification.
            let declaration = capabilities.map(|provided| DeclaredCapabilities {
                provides: provided,
                remedies: BTreeSet::new(),
                variables: None,
                prerequisite: None,
            });
            provides.insert(package_id.to_owned(), declaration);
        }
        IrreversiblePackages::new(provides)
    }

    /// Workflow #357 DB-1 (register §1.65 TB3, TB4): the tables of every sound game root below
    /// the configured standard-pack root, read as the Runtime's startup and check-config read
    /// them, their column expiries judged at `now_unix_ms`. A broken game root's tables are not
    /// read and the root is not listed (check-config and the Runtime's start report it); a root
    /// that cannot be listed is the warning `package_binding_unreadable`, and a `tables/` that
    /// cannot be listed is the warning `standard_pack_table_unreadable`. Workflow #477 PC-1: a
    /// sound root also lists the display part of its `pack-catalog.json` (`ui`), that file's
    /// `display` and the index both ways (`index`) ([`Rows::game_catalog`], the pools those of its
    /// `schedule.json`); a directory that is a game root only by its `pack-catalog.json`, which
    /// neither check-config nor the Runtime reads, is the warning `standard_pack_root_invalid`
    /// `bundle_missing` and is not listed (R-11's rule of `ui.json`, which nothing reads now).
    fn standard_packs(&mut self, configured: &Path, now_unix_ms: u64) -> StandardPacksRow {
        let root = self.resolve(configured);
        let mut games = Vec::new();
        match game_directories(&root) {
            Some(directories) => {
                for (game, directory) in directories {
                    let sound = match sound_game_root(&directory, &game) {
                        Ok(Some(sound)) => sound,
                        Ok(None) => continue,
                        Err(issue) => {
                            self.warn(root_invalid(&game, &directory, issue));
                            continue;
                        }
                    };
                    let tables = match read_standard_pack_tables(&directory, &game) {
                        Ok(files) => files
                            .iter()
                            .map(|file| StandardPackTableReport::of(file, now_unix_ms))
                            .collect(),
                        Err(problem) => {
                            self.warn(problem);
                            Vec::new()
                        }
                    };
                    // `schedule.json` is read for the catalog's pools only when the root holds the
                    // catalog, so that a root without it answers as before; fix round 1: read
                    // under its size limit (one byte more says it is larger, which its reader
                    // refuses, and then no pool is judged).
                    let has_catalog =
                        fs::symlink_metadata(directory.join(STANDARD_PACK_CATALOG_FILE)).is_ok();
                    let facts = if has_catalog {
                        match read_capped(
                            &directory.join(STANDARD_PACK_SCHEDULE_FILE),
                            MAX_STANDARD_PACK_SCHEDULE_BYTES as u64,
                        ) {
                            Ok(schedule) => schedule_facts(Some(schedule.as_slice())),
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                schedule_facts(None)
                            }
                            Err(error) => {
                                self.unreadable_file(
                                    &directory.join(STANDARD_PACK_SCHEDULE_FILE),
                                    &error,
                                );
                                None
                            }
                        }
                    } else {
                        None
                    };
                    let catalog =
                        self.game_catalog(&directory, &game, &sound.registry, facts.as_ref());
                    games.push(StandardPackGameRow {
                        game,
                        tables,
                        ui: catalog.as_ref().map(StandardPackCatalog::ui),
                        display: catalog
                            .as_ref()
                            .and_then(StandardPackCatalog::display)
                            .cloned(),
                        index: catalog.as_ref().map(StandardPackCatalog::index),
                    });
                }
            }
            None => self.unreadable(&root, None),
        }
        StandardPacksRow {
            root: root.display().to_string(),
            games,
        }
    }
}

/// The game directories below a standard-pack root, by name; `None` when the root cannot be
/// listed.
fn game_directories(root: &Path) -> Option<Vec<(String, PathBuf)>> {
    let mut games = Vec::new();
    for entry in fs::read_dir(root).ok()? {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        let name = entry.file_name();
        if kind.is_dir()
            && let Some(name) = name.to_str()
        {
            games.push((name.to_owned(), entry.path()));
        }
    }
    games.sort();
    Some(games)
}

/// The sound game root of `game` at `directory` as the Runtime reads it (the contract's
/// [`read_standard_pack_root`] over its root files, and `tables/` making it one); `None` for a
/// root that is broken or whose root files cannot be read, and for a directory that is no game
/// root. Workflow #477 PC-1 (R-11's rule, of the file that replaced `ui.json`): a directory that is
/// a game root only by its `pack-catalog.json` (no other root file, no `tables/`) is the contract's
/// refusal of [`read_standard_pack_root_with_catalog`], `bundle_missing`: neither the Runtime nor
/// check-config reads the file, so `packs` reports it.
fn sound_game_root(
    directory: &Path,
    game: &str,
) -> Result<Option<StandardPackRoot>, StandardPackRootIssue> {
    let read = |file: &str| match fs::read(directory.join(file)) {
        Ok(bytes) => Some(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    };
    // Workflow #392 DA-4: `display-layout.json` is checked as the Runtime checks it.
    let (Some(bundle), Some(pages), Some(interrupts), Some(navigation), Some(display_layout)) = (
        read(STANDARD_PACK_BUNDLE_FILE),
        read(STANDARD_PACK_PAGES_FILE),
        read(STANDARD_PACK_INTERRUPTS_FILE),
        read(STANDARD_PACK_NAVIGATION_FILE),
        read(STANDARD_PACK_DISPLAY_LAYOUT_FILE),
    ) else {
        return Ok(None);
    };
    let tables = fs::symlink_metadata(directory.join(STANDARD_PACK_TABLES_DIRECTORY)).is_ok();
    let catalog = fs::symlink_metadata(directory.join(STANDARD_PACK_CATALOG_FILE)).is_ok();
    let files = StandardPackRootBytes {
        bundle: bundle.as_deref(),
        pages: pages.as_deref(),
        interrupts: interrupts.as_deref(),
        navigation: navigation.as_deref(),
        tables,
        display_layout: display_layout.as_deref(),
    };
    match read_standard_pack_root(files, game) {
        Ok(Some(root)) => Ok(Some(root)),
        Ok(None) => read_standard_pack_root_with_catalog(files, catalog, game),
        Err(_) => Ok(None),
    }
}

/// Workflow #477 PC-1: the pools the `schedule.json` of a game root declares, which its
/// `pack-catalog.json` may name, and (Workflow #477 CV-1) the rules and valuations a version 2 file
/// is held to: none for a root without the file (`schedule` `None`), `None` for one whose file the
/// contract's reader refuses (that refusal is the composition's, and no reference of the catalog to
/// it is judged by `packs` then).
fn schedule_facts(schedule: Option<&[u8]>) -> Option<CatalogScheduleFacts> {
    CatalogScheduleFacts::from_schedule_bytes(schedule)
}

/// A refused root file of the game root `directory` of `game` as `standard_pack_root_invalid`:
/// the game, the refused file's path, its problem and its pointer.
fn root_invalid(game: &str, directory: &Path, issue: StandardPackRootIssue) -> Outcome {
    Outcome::new(SharedCode::StandardPackRootInvalid)
        .game(game)
        .path(directory.join(issue.file))
        .standard_pack_problem(issue.problem)
        .json_pointer(issue.pointer)
}

/// R-11: the bytes of the file `path`, at most `limit + 1` of them (one more than `limit` says
/// the file is larger); a file that does not exist or cannot be read is the OS error.
fn read_capped(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Workflow #429 R-11, Workflow #455 G-R2s: what the package at `package` provides by its
/// `control.json` (contracts/remedies.md §2.2): each capability of its `provides`, `true` when an
/// entry marks it `irreversible`; none without `provides`. When the control file cannot be read,
/// is larger than 1 MiB or does not decode, the warning `package_binding_unreadable` with the
/// control file's path and the failure beneath it.
fn control_provides(package: &Path) -> Result<BTreeMap<String, bool>, Outcome> {
    let path = package.join(CONTROL_FILE);
    let unreadable = Outcome::new(ActingctlCode::PackageBindingUnreadable).path(&path);
    let bytes = match read_capped(&path, MAX_CONTROL_BYTES) {
        Ok(bytes) if bytes.len() as u64 <= MAX_CONTROL_BYTES => bytes,
        Ok(_) => return Err(unreadable),
        Err(error) => {
            return Err(unreadable.caused_by(Outcome::from_io_error(&error, IoOp::Read)));
        }
    };
    match serde_json::from_slice::<ControlProvides>(&bytes) {
        Ok(control) => {
            let mut capabilities = BTreeMap::new();
            for provided in control.provides.iter().flatten() {
                *capabilities
                    .entry(provided.capability().to_owned())
                    .or_insert(false) |= provided.irreversible();
            }
            Ok(capabilities)
        }
        Err(error) => Err(unreadable.caused_by(
            Outcome::new(ContractCode::ForeignDataError)
                .raw_source(RawSource::Json)
                .raw_text(error.to_string()),
        )),
    }
}

/// ROUT-L RL-1c: one game root as the composer reads it: the root, the bundle's maintenance
/// entries, and `schedule.json`'s bytes when the root holds one.
struct ScheduleGame {
    root: StandardPackRoot,
    maintenance: Vec<BundleMaintenance>,
    schedule: Option<Vec<u8>>,
    /// Workflow #477 CV-2 (register §1.508): `pack-catalog.json`'s bytes, read for a
    /// `schedule.json` that names `catalog_business`, whose rules the composer takes their business
    /// part from it for; `None` otherwise.
    catalog: Option<Vec<u8>>,
}

/// ROUT-L RL-1c: the game root of `game` at `directory` as the scheduler workbench reads it for
/// the composer (its root files by the contract crate's [`read_standard_pack_root`], the
/// bundle's maintenance entries, `schedule.json`); `None` when the directory holds no game root.
/// A file that cannot be read is `package_binding_unreadable` with its `path`; a broken root is
/// `standard_pack_root_invalid` with the game, the refused file, its problem and pointer.
/// Workflow #477 PC-1: a directory that is a game root only by its `pack-catalog.json` is such a
/// broken root (`bundle_missing`, [`read_standard_pack_root_with_catalog`]); the file itself is
/// read by [`Rows::game_catalog`] and never breaks the root.
fn schedule_game(directory: &Path, game: &str) -> Result<Option<ScheduleGame>, Outcome> {
    let read = |file: &str| {
        let path = directory.join(file);
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Outcome::new(ActingctlCode::PackageBindingUnreadable)
                .path(path)
                .caused_by(Outcome::from_io_error(&error, IoOp::Read))),
        }
    };
    let bundle = read(STANDARD_PACK_BUNDLE_FILE)?;
    let pages = read(STANDARD_PACK_PAGES_FILE)?;
    let interrupts = read(STANDARD_PACK_INTERRUPTS_FILE)?;
    let navigation = read(STANDARD_PACK_NAVIGATION_FILE)?;
    let display_layout = read(STANDARD_PACK_DISPLAY_LAYOUT_FILE)?;
    let tables = fs::symlink_metadata(directory.join(STANDARD_PACK_TABLES_DIRECTORY)).is_ok();
    let catalog = fs::symlink_metadata(directory.join(STANDARD_PACK_CATALOG_FILE)).is_ok();
    let root = read_standard_pack_root_with_catalog(
        StandardPackRootBytes {
            bundle: bundle.as_deref(),
            pages: pages.as_deref(),
            interrupts: interrupts.as_deref(),
            navigation: navigation.as_deref(),
            tables,
            display_layout: display_layout.as_deref(),
        },
        catalog,
        game,
    )
    .map_err(|issue| root_invalid(game, directory, issue))?;
    let Some(root) = root else {
        return Ok(None);
    };
    let maintenance = bundle
        .as_deref()
        .and_then(|bundle| serde_json::from_slice::<BundleIndex>(bundle).ok())
        .map(|index| index.maintenance().to_vec())
        .unwrap_or_default();
    let schedule = read(STANDARD_PACK_SCHEDULE_FILE)?;
    // Workflow #477 CV-2: the catalog the composer takes a switched file's business part from.
    let catalog = match &schedule {
        Some(bytes) if standard_pack_schedule_takes_catalog(bytes) => {
            read(STANDARD_PACK_CATALOG_FILE)?
        }
        _ => None,
    };
    Ok(Some(ScheduleGame {
        root,
        maintenance,
        schedule,
        catalog,
    }))
}

/// Workflow #526 standby (since 0.12.200): the servers the game root of `game` at `directory` lists
/// packages of, for the row `standby packages`; `None` when the directory holds no game root. Read
/// and refused as [`schedule_game`] reads and refuses one.
pub(crate) fn game_servers(
    directory: &Path,
    game: &str,
) -> Result<Option<BTreeSet<String>>, Outcome> {
    Ok(schedule_game(directory, game)?.map(|found| {
        found
            .root
            .registry
            .listed()
            .into_iter()
            .map(|(_, server)| server)
            .collect()
    }))
}

enum PathKind {
    Directory,
    File,
    Unreadable,
}

/// A directory whose entries can be listed, a file that opens, or neither.
fn path_kind(path: &Path) -> PathKind {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => match fs::read_dir(path) {
            Ok(_) => PathKind::Directory,
            Err(_) => PathKind::Unreadable,
        },
        Ok(_) => match fs::File::open(path) {
            Ok(_) => PathKind::File,
            Err(_) => PathKind::Unreadable,
        },
        Err(_) => PathKind::Unreadable,
    }
}

/// The control file of a package folder that names its `package_id`: one file read, no hash (M-PKG
/// §4.3). A package file (a container) is not opened, so it has none here.
fn startup_control(path: &Path) -> Option<ControlFile> {
    let file = fs::File::open(path.join(CONTROL_FILE)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_CONTROL_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_CONTROL_BYTES {
        return None;
    }
    serde_json::from_slice::<ControlFile>(&bytes)
        .ok()
        .filter(|control| !control.package_id.is_empty())
}

/// Runs `packs` when the first argument names it; `None` leaves every other command to the
/// CLI. It takes no `--state-root`: it never connects to the Runtime (command table D5). One
/// result line on stdout (Workflow #378 A5): the bindings with `package_bindings_reported`, or
/// `{outcome}` with the refusal (a flag refusal's developer line adds the usage) and exit 1.
pub fn dispatch(arguments: &[OsString]) -> Option<cli_line::Exit> {
    dispatch_within(arguments, None)
}

/// Workflow #434 LAB-5G1b: [`dispatch`] within the caller's `budget`: none, the whole document
/// with its warnings, as the command line prints it; with one, [`Answer::within_budget`], a
/// document written whole carried on the line as `{source, export}` with `answer_exported` its
/// one warning ([`budget::line_members`]).
pub fn dispatch_within(
    arguments: &[OsString],
    budget: Option<&Budget<'_>>,
) -> Option<cli_line::Exit> {
    if arguments.first()?.to_str()? != COMMAND {
        return None;
    }
    Some(match run(&arguments[1..], budget) {
        Ok(document) => cli_line::success(
            document,
            &Outcome::new(ActingctlCode::PackageBindingsReported),
        ),
        Err(PacksError(outcome)) if outcome.is(ActingctlCode::ActingctlUsageInvalid) => {
            cli_line::failure(&outcome, Some(USAGE))
        }
        Err(PacksError(outcome)) => cli_line::failure(&outcome, None),
    })
}

#[derive(Default)]
struct Flags {
    root: Option<PathBuf>,
    instance: Option<String>,
    role: Option<Role>,
}

/// Workflow #434 LAB-5B1: the flags `packs` takes, each with a value; [`parse`] refuses any other
/// as `unknown`.
pub const FLAGS: [&str; 3] = ["--root", "--instance", "--role"];

/// Each flag at most once and with its value; any other argument is a usage error naming the
/// flag (`argument`) and what is wrong with it (`argument_problem`).
fn parse(arguments: &[OsString]) -> Result<Flags, PacksError> {
    let mut flags = Flags::default();
    let mut index = 0;
    while index < arguments.len() {
        let flag = arguments[index]
            .to_str()
            .ok_or_else(|| PacksError::usage(&arguments[index], ArgumentProblem::NotUtf8))?;
        // Workflow #434 LAB-5B1: the flags it takes are [`FLAGS`].
        if !FLAGS.contains(&flag) {
            return Err(PacksError::usage(flag, ArgumentProblem::Unknown));
        }
        let given = match flag {
            "--root" => flags.root.is_some(),
            "--instance" => flags.instance.is_some(),
            "--role" => flags.role.is_some(),
            _ => return Err(PacksError::usage(flag, ArgumentProblem::Unknown)),
        };
        if given {
            return Err(PacksError::usage(flag, ArgumentProblem::Repeated));
        }
        let value = arguments
            .get(index + 1)
            .ok_or_else(|| PacksError::usage(flag, ArgumentProblem::ValueMissing))?;
        if flag == "--root" {
            flags.root = Some(PathBuf::from(value));
        } else {
            let text = value
                .to_str()
                .ok_or_else(|| PacksError::usage(flag, ArgumentProblem::NotUtf8))?;
            if text.trim().is_empty() {
                return Err(PacksError::usage(flag, ArgumentProblem::ValueMissing));
            }
            if flag == "--instance" {
                flags.instance = Some(text.to_owned());
            } else {
                flags.role = Some(
                    Role::parse(text)
                        .ok_or_else(|| PacksError::usage(flag, ArgumentProblem::NotRecognised))?,
                );
            }
        }
        index += 2;
    }
    Ok(flags)
}

/// Workflow #434 LAB-5B1 (test builds and, since Workflow #434 LW-1, the feature `test-hooks`, for
/// `core_ops::handed_refusal`): [`parse`]'s refusal of the words [`dispatch_within`]
/// is given (its command's word first), if any.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn parse_refusal(arguments: &[OsString]) -> Option<Outcome> {
    parse(&arguments[1..]).err().map(|error| error.outcome())
}

/// The CLI's document: the bindings and their warnings, each `{outcome}` in this process's
/// detail. One that does not encode is `actingctl_output_failed`, caused by the encoder's
/// failure. Workflow #434 LAB-5G1b: within the caller's `budget` (none: the document whole, as
/// before).
fn run(
    arguments: &[OsString],
    budget: Option<&Budget<'_>>,
) -> Result<Map<String, Value>, PacksError> {
    let flags = parse(arguments)?;
    let (installation, config) = selected_config(flags.root.as_deref())?;
    let answer = read_with_tables(
        installation.as_ref(),
        &config,
        &Query {
            instance: flags.instance.as_deref(),
            role: flags.role,
        },
    )?;
    let warnings = answer
        .warnings()
        .iter()
        .map(cli_line::warning)
        .collect::<Vec<_>>();
    let fitted = answer
        .within_budget(budget, &cli_line::warning)
        .map_err(PacksError)?;
    Ok(budget::line_members(fitted, "packs", warnings))
}

/// The selected configuration generation, found as mcp-serve finds it (`mcp/runtime.rs`): this
/// process's install selection; else the install selection of `--root`; else
/// `<root>\actingd.config.json` of a root without one, `--root` or the install root this
/// executable runs from. An installed process reads its root's selection again here, from
/// `install\active.json` as it is now (`current_selection`), not the one it holds from its start:
/// `ac_packs` calls this at every call with the server's `--root`, so a long-running mcp-serve
/// answers the generation selected now, as a fresh `actingctl packs` does (train 4 review
/// ruling), also when the fixed entry started it with an inherited selection (Workflow #389
/// MCP-7 scope extension).
pub fn selected_config(
    root: Option<&Path>,
) -> Result<(Option<InstalledProcess>, PathBuf), PacksError> {
    // The install selection of this process cannot be read: the contract's code.
    let process = actingcommand_contract::process_installation()
        .map_err(|error| PacksError(Outcome::new(error.code())))?;
    if let Some(selected) = process {
        if let Some(given) = root {
            // `--root` that does not resolve, or is not the install root this actingctl runs
            // from (`install_root`).
            let root = fs::canonicalize(given).map_err(|error| {
                PacksError(
                    Outcome::new(ActingctlCode::InstallRootUnresolved)
                        .path(given)
                        .caused_by(Outcome::from_io_error(&error, IoOp::Canonicalize)),
                )
            })?;
            if root != selected.root() {
                return Err(PacksError(
                    Outcome::new(ActingctlCode::InstallProcessRootMismatch)
                        .path(root)
                        .install_root(selected.root()),
                ));
            }
        }
        let current = current_selection(selected.root())?;
        let config = current.config_path();
        return Ok((Some(current), config));
    }
    if let Some(root) = root {
        // The install selection of `--root` cannot be read: the contract's code.
        let selected =
            InstalledProcess::read(root).map_err(|error| PacksError(Outcome::new(error.code())))?;
        return Ok(match selected {
            Some(selected) => {
                let config = selected.config_path();
                (Some(selected), config)
            }
            None => (None, root.join(ROOT_CONFIG_FILE)),
        });
    }
    // actingctl does not run from an install root, and no `--root` was given.
    executable_install_root()
        .map(|root| (None, root.join(ROOT_CONFIG_FILE)))
        .ok_or_else(|| PacksError(Outcome::new(ActingctlCode::InstallRootUnresolved)))
}

/// The selection `install\active.json` of the install root `root` holds now (Workflow #389 MCP-7
/// scope extension). An installed process holds the selection of its start for its whole life:
/// the one the fixed entry `<root>\runtime\actingctl.exe` handed it (`InstalledProcess::read`
/// prefers that inherited snapshot), or the one its slot read when it started. A long-running
/// process (mcp-serve) reads this instead at every call, as a process started now through the
/// fixed entry would be handed it. A selection that cannot be read answers the contract's install
/// code, one the root no longer has `install_selection_unavailable`.
pub fn current_selection(root: &Path) -> Result<InstalledProcess, PacksError> {
    InstalledProcess::read_active(root)
        .map_err(|error| PacksError(Outcome::new(error.code())))?
        .ok_or_else(|| PacksError(Outcome::new(SharedCode::InstallSelectionUnavailable)))
}

/// Two levels above the running executable when `<root>\runtime\BUILD-MANIFEST.json` is a
/// file, as mcp-serve's install detection; `actingctl overview` finds its install the same way.
pub fn executable_install_root() -> Option<PathBuf> {
    let executable = fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    let root = executable.parent()?.parent()?.to_path_buf();
    root.join("runtime")
        .join("BUILD-MANIFEST.json")
        .is_file()
        .then_some(root)
}

// Test-only: Workflow #389 MCP-11, the refusals of `packs` (command table §4.12, ruling Q6).
#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::outcome::Category;
    use tempfile::TempDir;

    /// A configuration with one instance and no package binding.
    const ONE_INSTANCE: &str =
        r#"{"instances": [{"alias": "node-a", "instance_id": "neutral-a"}]}"#;

    #[track_caller]
    fn refused(answer: Result<Answer, PacksError>) -> PacksError {
        match answer {
            Ok(_) => panic!("packs answered where a refusal is required"),
            Err(error) => error,
        }
    }

    #[test]
    fn each_refusal_of_packs_carries_its_registered_code() {
        let root = TempDir::new().expect("tempdir");
        let config = root.path().join(ROOT_CONFIG_FILE);
        let everything = Query::default();

        // Ruling Q6: a configuration that cannot be read is actingd's config_read_failed,
        // one that does not decode its config_decode_failed, both shared through SharedCode.
        let missing = refused(read(None, &config, &everything)).outcome();
        assert!(missing.is(SharedCode::ConfigReadFailed), "{missing}");
        assert_eq!(missing.category(), Category::Error);

        fs::write(&config, b"not json").expect("write configuration");
        let malformed = refused(read(None, &config, &everything)).outcome();
        assert!(malformed.is(SharedCode::ConfigDecodeFailed), "{malformed}");
        assert_eq!(malformed.category(), Category::Error);

        // Command table §2.1: a selector that names no configured instance is instance_unknown.
        fs::write(&config, ONE_INSTANCE).expect("write configuration");
        let unknown = refused(read(
            None,
            &config,
            &Query {
                instance: Some("node-z"),
                role: None,
            },
        ))
        .outcome();
        assert!(
            unknown.is(actingcommand_contract::RuntimeErrorCode::InstanceUnknown.code()),
            "{unknown}"
        );
        assert_eq!(unknown.category(), Category::Error);
    }

    // ROUT-L RL-1c (#411; work order `rd-1027/brief-rl1c.md`, tests C-1 and C-6): a neutral game
    // root below `standard_packs.root`, bound by `policy.facts.instances`.
    const GAME: &str = "fixture-game-a";
    const GAME_B: &str = "fixture-game-b";
    const SERVER: &str = "fixture-server-a";
    const FIRST: &str = "fixture.first";
    const SECOND: &str = "fixture.second";

    /// The installation rows of an answer, as the CLI prints them.
    fn installation_rows(answer: &Answer) -> Value {
        serde_json::to_value(answer.packs()).expect("encode the answer")["installation"].clone()
    }

    /// C-1 (work order item 1): a composer-mode configuration (a `policy` without `catalog` and
    /// `procedure_manifest`) decodes, and `packs` lists the procedures the composer makes from the
    /// bound games' `schedule.json`, one row each in `procedure_ref` order: the package, its
    /// place below the game root, the Runtime's package operation, scheduled. A composed package
    /// that is not there and an instance's resource package that is not there are each
    /// `package_binding_unreadable`; the bound game whose `schedule.json` is refused is
    /// `standard_pack_root_invalid` and has no row. The overview's read (no composition) decodes
    /// the same file and keeps the instances' checks.
    #[test]
    fn rl1c_c1_packs_lists_the_composed_procedures_of_a_composer_mode_configuration() {
        use crate::standard_pack_schedule_fixture::{bundle, rule, schedule, write_json};
        let root = TempDir::new().expect("tempdir");
        let packages = root.path().join("packages");
        write_json(
            &packages.join(GAME).join("bundle.json"),
            &bundle(GAME, SERVER, &[FIRST, SECOND]),
        );
        write_json(
            &packages.join(GAME).join("schedule.json"),
            &schedule(&[
                rule("fixture.read", FIRST, false),
                rule("fixture.clock", SECOND, true),
            ]),
        );
        fs::create_dir_all(packages.join(GAME).join(FIRST)).expect("the first package");
        write_json(
            &packages.join(GAME_B).join("bundle.json"),
            &bundle(GAME_B, SERVER, &[FIRST]),
        );
        fs::write(packages.join(GAME_B).join("schedule.json"), b"{").expect("schedule.json");
        let config = root.path().join(ROOT_CONFIG_FILE);
        let document = serde_json::json!({
            "instances": [
                {"alias": "node-a", "instance_id": "neutral-a",
                 "resource_package": "missing-resources"},
                {"alias": "node-b", "instance_id": "neutral-b",
                 "startup_package": {"package": "missing-startup"}}
            ],
            "standard_packs": {"root": "packages"},
            "policy": {
                "facts": {"instances": [
                    {"instance_id": "node-a", "game_id": GAME, "server_id": SERVER},
                    {"instance_id": "node-b", "game_id": GAME_B, "server_id": SERVER}
                ]}
            }
        });
        fs::write(&config, document.to_string()).expect("write configuration");

        let answer = read_with_tables(None, &config, &Query::default())
            .unwrap_or_else(|error| panic!("packs reads a composer-mode configuration: {error}"));

        let base = Path::new(&answer.packs().source().config)
            .parent()
            .expect("the configuration's folder")
            .to_path_buf();
        let place = |game: &str, package: &str| {
            base.join("packages")
                .join(game)
                .join(package)
                .display()
                .to_string()
        };
        // R-11 (register §1.240) adds `task_ids` to each composed row; neither package has a
        // readable control.json, so neither row has `irreversible`. Its server is its game
        // root's word.
        let row = |package: &str, readable: bool, task: &str| {
            serde_json::json!({
                "role": "procedure",
                "package_id": package,
                "server": SERVER,
                "path": place(GAME, package),
                "readable": readable,
                "procedure_ref": format!("package.{package}"),
                "operation_id": "operation.package.run",
                "scheduled": true,
                "task_ids": [task],
            })
        };
        assert_eq!(
            installation_rows(&answer),
            serde_json::json!([
                row(FIRST, true, "fixture.read"),
                row(SECOND, false, "fixture.clock")
            ])
        );
        let warnings = answer.warnings();
        let unreadable = warnings
            .iter()
            .filter(|warning| warning.is(ActingctlCode::PackageBindingUnreadable))
            .map(|warning| warning.value("path").cloned())
            .collect::<Vec<_>>();
        assert!(
            unreadable.contains(&Some(Value::from(place(GAME, SECOND)))),
            "{warnings:?}"
        );
        assert!(
            unreadable.contains(&Some(Value::from(
                base.join("missing-resources").display().to_string()
            ))),
            "the resource package check runs again: {warnings:?}"
        );
        // RL-1c fix 1 (review L3): the startup-package check of item 1 runs again too.
        assert!(
            warnings.iter().any(|warning| {
                warning.is(ActingctlCode::PackageBindingUnreadable)
                    && warning.value("path")
                        == Some(&Value::from(
                            base.join("missing-startup").display().to_string(),
                        ))
                    && warning.value("alias") == Some(&Value::from("node-b"))
            }),
            "the startup package check runs again: {warnings:?}"
        );
        let refused = warnings
            .iter()
            .filter(|warning| warning.is(SharedCode::StandardPackRootInvalid))
            .collect::<Vec<_>>();
        assert_eq!(refused.len(), 1, "{warnings:?}");
        assert_eq!(
            refused[0].value("game"),
            Some(&Value::from(GAME_B)),
            "{warnings:?}"
        );
        assert_eq!(
            refused[0].value("path"),
            Some(&Value::from(
                base.join("packages")
                    .join(GAME_B)
                    .join("schedule.json")
                    .display()
                    .to_string()
            )),
            "{warnings:?}"
        );
        // RL-1c fix 1 (review M1): the refused file, by its sha256.
        assert_eq!(
            refused[0].value("actual_digest"),
            Some(&Value::from(format!(
                "sha256:{:x}",
                <sha2::Sha256 as sha2::Digest>::digest(b"{")
            ))),
            "{warnings:?}"
        );

        let overview = read(None, &config, &Query::default())
            .unwrap_or_else(|error| panic!("the overview's read decodes it: {error}"));
        assert_eq!(installation_rows(&overview), serde_json::json!([]));
        assert!(
            overview
                .warnings()
                .iter()
                .any(|warning| warning.is(ActingctlCode::PackageBindingUnreadable)),
            "{:?}",
            overview.warnings()
        );
    }

    /// C-6 (work order, tests): a catalog-mode configuration answers as before: its installation
    /// rows are its `policy.procedure_manifest` bindings, and the bound game's `schedule.json` is
    /// not composed.
    #[test]
    fn rl1c_c6_a_catalog_mode_configuration_lists_its_procedure_bindings_as_before() {
        use crate::standard_pack_schedule_fixture::{bundle, rule, schedule, write_json};
        let root = TempDir::new().expect("tempdir");
        let packages = root.path().join("packages");
        write_json(
            &packages.join(GAME).join("bundle.json"),
            &bundle(GAME, SERVER, &[FIRST]),
        );
        write_json(
            &packages.join(GAME).join("schedule.json"),
            &schedule(&[rule("fixture.read", FIRST, false)]),
        );
        fs::create_dir_all(packages.join(GAME).join(FIRST)).expect("the package");
        let config = root.path().join(ROOT_CONFIG_FILE);
        let document = serde_json::json!({
            "instances": [{"alias": "node-a", "instance_id": "neutral-a"}],
            "standard_packs": {"root": "packages"},
            "policy": {
                "facts": {"instances": [
                    {"instance_id": "node-a", "game_id": GAME, "server_id": SERVER}
                ]},
                "catalog": {
                    "tasks": "policy/tasks.json",
                    "pools": "policy/pools.json",
                    "activity": "policy/activity.json",
                    "timeline": "policy/timeline.json"
                },
                "catalog_approval_ids": ["approval:fixture-a"],
                "procedure_manifest": [{
                    "procedure_ref": "package.neutral.task",
                    "operation_id": "neutral.task",
                    "yield_points": [],
                    "scheduled_execution": {
                        "mode": "fixture_simulation",
                        "package_path": "policy/task.zip"
                    }
                }]
            }
        });
        fs::write(&config, document.to_string()).expect("write configuration");

        let answer = read_with_tables(None, &config, &Query::default())
            .unwrap_or_else(|error| panic!("packs reads a catalog-mode configuration: {error}"));

        let base = Path::new(&answer.packs().source().config)
            .parent()
            .expect("the configuration's folder")
            .to_path_buf();
        assert_eq!(
            installation_rows(&answer),
            serde_json::json!([{
                "role": "procedure",
                "package_id": "neutral.task",
                "path": base.join("policy").join("task.zip").display().to_string(),
                "readable": false,
                "procedure_ref": "package.neutral.task",
                "operation_id": "neutral.task",
                "scheduled": true,
            }])
        );
    }

    /// The server a package was made on, in the rows of the instances: a startup package's
    /// directory shows the `server` of its control file, whatever server its instance is bound to
    /// (nothing is compared, and no warning says so); a control file without one, or with one that
    /// is no text, leaves the row without it and as readable as before; a package file is not
    /// opened, so it shows neither its id nor its server.
    #[test]
    fn server_show_a_startup_row_names_the_server_its_package_was_made_on() {
        use crate::standard_pack_schedule_fixture::write_json;
        let root = TempDir::new().expect("tempdir");
        for (directory, control) in [
            (
                "made-elsewhere",
                serde_json::json!({"package_id": FIRST, "server": "fixture-server-b"}),
            ),
            ("unsaid", serde_json::json!({"package_id": FIRST})),
            (
                "no-text",
                serde_json::json!({"package_id": FIRST, "server": 7}),
            ),
        ] {
            write_json(&root.path().join(directory).join(CONTROL_FILE), &control);
        }
        fs::write(root.path().join("container.zip"), b"not opened").expect("a package file");
        let packages = ["made-elsewhere", "unsaid", "no-text", "container.zip"];
        let config = root.path().join(ROOT_CONFIG_FILE);
        let document = serde_json::json!({
            "instances": packages
                .iter()
                .map(|package| serde_json::json!({
                    "alias": package,
                    "instance_id": format!("neutral-{package}"),
                    "startup_package": {"package": package}
                }))
                .collect::<Vec<_>>(),
            "policy": {"facts": {"instances": packages
                .iter()
                .map(|package| serde_json::json!({
                    "instance_id": package, "game_id": GAME, "server_id": SERVER
                }))
                .collect::<Vec<_>>()}}
        });
        fs::write(&config, document.to_string()).expect("write configuration");

        let answer = r11_answer(&config);

        assert!(answer.warnings().is_empty(), "{:?}", answer.warnings());
        let answered = serde_json::to_value(answer.packs()).expect("encode the answer");
        let shown = answered["instances"]
            .as_array()
            .expect("the instances' rows")
            .iter()
            .map(|instance| {
                let row = &instance["packs"][0];
                (
                    row["readable"].clone(),
                    row.get("package_id").cloned(),
                    row.get("server").cloned(),
                )
            })
            .collect::<Vec<_>>();
        let id = Some(Value::from(FIRST));
        assert_eq!(
            shown,
            [
                (
                    Value::Bool(true),
                    id.clone(),
                    Some(Value::from("fixture-server-b"))
                ),
                (Value::Bool(true), id.clone(), None),
                (Value::Bool(true), id, None),
                (Value::Bool(true), None, None),
            ],
            "{answered}"
        );
    }

    // Workflow #429 R-11 (register §1.240; work order `rd-1031/brief-r11.md`, tests 3 to 5):
    // neutral packages whose `control.json` declares `provides` or not.
    const IRREVERSIBLE: &str = "fixture.irreversible";
    const REVERSIBLE: &str = "fixture.reversible";
    const PLAIN: &str = "fixture.plain";

    /// One package of a game root: its rule's id, its package id and its `control.json` (none
    /// when `None`).
    type R11Package = (&'static str, &'static str, Option<Value>);

    /// A `control.json` of `package_id` whose `provides` names one irreversible capability.
    fn irreversible_control(package_id: &str) -> Value {
        serde_json::json!({
            "package_id": package_id,
            "provides": [
                {"capability": "cap_a"},
                {"capability": "cap_b", "irreversible": true, "parameters": [
                    {"name": "param_a", "options": ["opt_a", "opt_b"], "default": "opt_a"}
                ]}
            ]
        })
    }

    /// A `control.json` of `package_id` whose `provides` names no irreversible capability.
    fn reversible_control(package_id: &str) -> Value {
        serde_json::json!({
            "package_id": package_id,
            "provides": [{"capability": "cap_c", "irreversible": false}]
        })
    }

    /// A `control.json` of `package_id` without `provides`.
    fn plain_control(package_id: &str) -> Value {
        serde_json::json!({"package_id": package_id})
    }

    /// R-11: below `root`, per game of `games` its game root under `packages/` (a bundle of its
    /// packages on SERVER, a `schedule.json` of one clock rule per package, each package's
    /// directory with its `control.json` when given), and a composer-mode configuration binding
    /// each (instance, game) of `bound`. Answers the configuration's path.
    fn r11_install(
        root: &Path,
        games: &[(&str, Vec<R11Package>)],
        bound: &[(&str, &str)],
    ) -> PathBuf {
        use crate::standard_pack_schedule_fixture::{bundle, rule, schedule, write_json};
        let packages = root.join("packages");
        for (game, packs) in games {
            let ids = packs
                .iter()
                .map(|(_, package_id, _)| *package_id)
                .collect::<Vec<_>>();
            write_json(
                &packages.join(game).join("bundle.json"),
                &bundle(game, SERVER, &ids),
            );
            let rules = packs
                .iter()
                .map(|(rule_id, package_id, _)| rule(rule_id, package_id, true))
                .collect::<Vec<_>>();
            write_json(
                &packages.join(game).join("schedule.json"),
                &schedule(&rules),
            );
            for (_, package_id, control) in packs {
                let directory = packages.join(game).join(package_id);
                fs::create_dir_all(&directory).expect("the package directory");
                if let Some(control) = control {
                    write_json(&directory.join(CONTROL_FILE), control);
                }
            }
        }
        let config = root.join(ROOT_CONFIG_FILE);
        let document = serde_json::json!({
            "instances": bound
                .iter()
                .map(|(alias, _)| serde_json::json!({
                    "alias": alias, "instance_id": format!("neutral-{alias}")
                }))
                .collect::<Vec<_>>(),
            "standard_packs": {"root": "packages"},
            "policy": {"facts": {"instances": bound
                .iter()
                .map(|(alias, game)| serde_json::json!({
                    "instance_id": alias, "game_id": game, "server_id": SERVER
                }))
                .collect::<Vec<_>>()}}
        });
        fs::write(&config, document.to_string()).expect("write configuration");
        config
    }

    /// The answer of `actingctl packs` (`ac_packs`'s reader) for `config`.
    fn r11_answer(config: &Path) -> Answer {
        read_with_tables(None, config, &Query::default())
            .unwrap_or_else(|error| panic!("packs reads the composer-mode configuration: {error}"))
    }

    /// Each installation row of `answer` by its `package_id`.
    fn rows_by_package(answer: &Answer) -> BTreeMap<String, Value> {
        installation_rows(answer)
            .as_array()
            .expect("the installation rows")
            .iter()
            .map(|row| {
                (
                    row["package_id"].as_str().expect("a package id").to_owned(),
                    row.clone(),
                )
            })
            .collect()
    }

    /// R-11 test 3: a game root without `ui.json` answers its rows as before, plus `task_ids`
    /// and `irreversible`: no `ui` or `display` on a row or on the game, and no warning.
    #[test]
    fn r11_t3_without_ui_json_the_rows_are_as_before_with_irreversible_and_task_ids() {
        let root = TempDir::new().expect("tempdir");
        let config = r11_install(
            root.path(),
            &[(
                GAME,
                vec![
                    (
                        "fixture.one",
                        IRREVERSIBLE,
                        Some(irreversible_control(IRREVERSIBLE)),
                    ),
                    ("fixture.two", PLAIN, Some(plain_control(PLAIN))),
                ],
            )],
            &[("node-a", GAME)],
        );

        let answer = r11_answer(&config);

        let base = Path::new(&answer.packs().source().config)
            .parent()
            .expect("the configuration's folder")
            .to_path_buf();
        let row = |package: &str, task: &str, irreversible: bool| {
            serde_json::json!({
                "role": "procedure",
                "package_id": package,
                "server": SERVER,
                "path": base.join("packages").join(GAME).join(package).display().to_string(),
                "readable": true,
                "procedure_ref": format!("package.{package}"),
                "operation_id": "operation.package.run",
                "scheduled": true,
                "task_ids": [task],
                "irreversible": irreversible,
            })
        };
        assert_eq!(
            installation_rows(&answer),
            serde_json::json!([
                row(IRREVERSIBLE, "fixture.one", true),
                row(PLAIN, "fixture.two", false)
            ])
        );
        assert_eq!(
            serde_json::to_value(answer.packs()).expect("encode the answer")["standard_packs"]["games"],
            serde_json::json!([{"game": GAME, "tables": []}])
        );
        assert!(answer.warnings().is_empty(), "{:?}", answer.warnings());
    }

    /// R-11 test 4: a package is irreversible exactly when an entry of its `control.json`
    /// `provides` declares `irreversible: true`; one whose `provides` declares none, or that has
    /// no `provides`, is not. A package whose control file cannot be read has no
    /// `irreversible` and a `package_binding_unreadable` warning names the file.
    #[test]
    fn r11_t4_irreversible_is_derived_from_the_package_s_provides() {
        const UNREAD: &str = "fixture.unread";
        let root = TempDir::new().expect("tempdir");
        let config = r11_install(
            root.path(),
            &[(
                GAME,
                vec![
                    (
                        "fixture.one",
                        IRREVERSIBLE,
                        Some(irreversible_control(IRREVERSIBLE)),
                    ),
                    (
                        "fixture.two",
                        REVERSIBLE,
                        Some(reversible_control(REVERSIBLE)),
                    ),
                    ("fixture.three", PLAIN, Some(plain_control(PLAIN))),
                    ("fixture.four", UNREAD, None),
                ],
            )],
            &[("node-a", GAME)],
        );

        let answer = r11_answer(&config);

        let rows = rows_by_package(&answer);
        let irreversible = |package: &str| rows[package].get("irreversible").cloned();
        assert_eq!(irreversible(IRREVERSIBLE), Some(Value::Bool(true)));
        assert_eq!(irreversible(REVERSIBLE), Some(Value::Bool(false)));
        assert_eq!(irreversible(PLAIN), Some(Value::Bool(false)));
        assert_eq!(irreversible(UNREAD), None);
        let control = Path::new(rows[UNREAD]["path"].as_str().expect("the package's path"))
            .join(CONTROL_FILE)
            .display()
            .to_string();
        let unreadable = answer
            .warnings()
            .iter()
            .filter(|warning| warning.is(ActingctlCode::PackageBindingUnreadable))
            .map(|warning| warning.value("path").cloned())
            .collect::<Vec<_>>();
        assert_eq!(
            unreadable,
            vec![Some(Value::from(control))],
            "{:?}",
            answer.warnings()
        );
    }

    /// R-11 test 5: each row's `task_ids` are the composed tasks that run its package, in id
    /// order: a rule composed for two instances of its game and server is the two tasks
    /// `<rule id>@<alias>`, one composed for a single instance keeps the rule's id.
    #[test]
    fn r11_t5_task_ids_are_the_composed_tasks_of_each_package() {
        let root = TempDir::new().expect("tempdir");
        let config = r11_install(
            root.path(),
            &[
                (
                    GAME,
                    vec![
                        (
                            "fixture.one",
                            IRREVERSIBLE,
                            Some(irreversible_control(IRREVERSIBLE)),
                        ),
                        ("fixture.two", PLAIN, Some(plain_control(PLAIN))),
                    ],
                ),
                (
                    GAME_B,
                    vec![(
                        "fixture.three",
                        REVERSIBLE,
                        Some(reversible_control(REVERSIBLE)),
                    )],
                ),
            ],
            &[("node-a", GAME), ("node-b", GAME), ("node-c", GAME_B)],
        );

        let answer = r11_answer(&config);

        let task_ids = rows_by_package(&answer)
            .into_iter()
            .map(|(package, row)| (package, row["task_ids"].clone()))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            task_ids,
            BTreeMap::from([
                (
                    IRREVERSIBLE.to_owned(),
                    serde_json::json!(["fixture.one@node-a", "fixture.one@node-b"])
                ),
                (
                    PLAIN.to_owned(),
                    serde_json::json!(["fixture.two@node-a", "fixture.two@node-b"])
                ),
                (REVERSIBLE.to_owned(), serde_json::json!(["fixture.three"])),
            ]),
            "{:?}",
            answer.warnings()
        );
    }

    /// Workflow #455 G-R2s (register §1.369; the coordinator's ruling 2 of 11-14): the composer's
    /// input lab-ops gives, from its own reading of each registered package's control file
    /// through the contract crate's one rule. A package that provides a capability another
    /// package of the root marks irreversible is irreversible (the whole-root rule), one whose
    /// capabilities nobody marks is not. With a package whose control file cannot be read, that
    /// package is unreadable and every package counts as irreversible; the answer names the
    /// control file once, as before.
    #[test]
    fn gr2s_the_offline_input_follows_the_whole_root_rule_and_an_unreadable_package() {
        const SHARED: &str = "fixture.shared";
        const UNREAD: &str = "fixture.unread";
        for unread in [false, true] {
            let root = TempDir::new().expect("tempdir");
            let mut packages: Vec<R11Package> = vec![
                (
                    "fixture.one",
                    IRREVERSIBLE,
                    Some(irreversible_control(IRREVERSIBLE)),
                ),
                (
                    "fixture.two",
                    SHARED,
                    Some(serde_json::json!({
                        "package_id": SHARED,
                        "provides": [{"capability": "cap_b"}]
                    })),
                ),
                ("fixture.three", PLAIN, Some(plain_control(PLAIN))),
            ];
            if unread {
                packages.push(("fixture.four", UNREAD, None));
            }
            let config = r11_install(root.path(), &[(GAME, packages)], &[("node-a", GAME)]);
            let packs = root.path().join("packages");
            let files = schedule_game(&packs.join(GAME), GAME)
                .unwrap_or_else(|warning| panic!("the root reads: {warning:?}"))
                .expect("a game root");
            let mut declared = BTreeMap::new();
            let irreversible = Rows::game_irreversibility(&packs, GAME, &files, &mut declared);
            assert_eq!(irreversible.package(IRREVERSIBLE), Some(true), "{unread}");
            assert_eq!(
                irreversible.package(SHARED),
                Some(true),
                "{unread}: whole root"
            );
            assert_eq!(irreversible.package(PLAIN), Some(false), "{unread}");
            assert_eq!(
                declared.len(),
                packages_count(unread),
                "{unread}: each read once"
            );
            if unread {
                assert_eq!(
                    irreversible.unreadable(),
                    &BTreeSet::from([UNREAD.to_owned()])
                );
                assert_eq!(irreversible.package(UNREAD), None);
                assert!(irreversible.counts_irreversible(PLAIN), "the safe side");
                let answer = r11_answer(&config);
                let rows = rows_by_package(&answer);
                let control = Path::new(rows[UNREAD]["path"].as_str().expect("the package's path"))
                    .join(CONTROL_FILE);
                let unreadable = answer
                    .warnings()
                    .iter()
                    .filter(|warning| warning.is(ActingctlCode::PackageBindingUnreadable))
                    .map(|warning| warning.value("path").cloned())
                    .collect::<Vec<_>>();
                assert_eq!(
                    unreadable,
                    vec![Some(Value::from(control.display().to_string()))],
                    "{:?}",
                    answer.warnings()
                );
            } else {
                assert!(irreversible.unreadable().is_empty());
                assert!(!irreversible.counts_irreversible(PLAIN));
            }
        }
    }

    /// How many packages the G-R2s fixture registers.
    fn packages_count(unread: bool) -> usize {
        if unread { 4 } else { 3 }
    }

    // Workflow #477 PC-1 (register §1.438; work order `rd-1116/brief-477-pc1-pack-catalog.md`, the
    // tests of `packs`): the R-11 fixture's game root, its `schedule.json` declaring two pools.
    const POOL_A: &str = "pool.fixture_a";
    const POOL_B: &str = "pool.fixture_b";

    /// A pool of constant capacity read from a fact, as the composer takes one.
    fn fixture_pool(id: &str) -> Value {
        serde_json::json!({
            "id": id,
            "capacity": 1000,
            "projection": {"kind": "none"},
            "observation": {"kind": "fact", "fact_key": format!("resource.{}", &id["pool.".len()..])},
            "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
            "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000}
        })
    }

    /// Below `root`, the R-11 fixture's game root of [`GAME`] with [`IRREVERSIBLE`] and [`PLAIN`],
    /// one instance bound to it, and its `schedule.json` declaring [`POOL_A`] and [`POOL_B`].
    /// Answers the configuration's path and the game root.
    fn pc1_install(root: &Path) -> (PathBuf, PathBuf) {
        use crate::standard_pack_schedule_fixture::write_json;
        let config = r11_install(
            root,
            &[(
                GAME,
                vec![
                    (
                        "fixture.one",
                        IRREVERSIBLE,
                        Some(irreversible_control(IRREVERSIBLE)),
                    ),
                    ("fixture.two", PLAIN, Some(plain_control(PLAIN))),
                ],
            )],
            &[("node-a", GAME)],
        );
        let game_root = root.join("packages").join(GAME);
        let path = game_root.join(STANDARD_PACK_SCHEDULE_FILE);
        let mut schedule: Value =
            serde_json::from_slice(&fs::read(&path).expect("schedule.json")).expect("JSON");
        schedule["pools"] = serde_json::json!([fixture_pool(POOL_A), fixture_pool(POOL_B)]);
        write_json(&path, &schedule);
        (config, game_root)
    }

    /// PC-1, `packs` with the file: each composed row carries its package's display as the file
    /// writes it (`ui`, absent for a package whose entry writes none), the file's `display` and its
    /// package's business part (`catalog`); the game carries the display part a client reads
    /// (`ui`: the groups and the packages' displays), the file's `display` and the index both ways
    /// (`index`). A file without a defect adds no warning.
    #[test]
    fn pc1_with_the_file_rows_carry_display_and_catalog_and_the_game_its_index() {
        use crate::standard_pack_schedule_fixture::write_json;
        let root = TempDir::new().expect("tempdir");
        let (config, game_root) = pc1_install(root.path());
        let display = serde_json::json!({"aspect_ratios": ["16:9"], "safe_area": "declared_word"});
        let irreversible_display = serde_json::json!({
            "package_id": IRREVERSIBLE,
            "title": {"en": "Irreversible"},
            "summary": {"en": "A fixture package."},
            "group": "group_a"
        });
        let irreversible_business = serde_json::json!({
            "consumes": [{"pool_id": POOL_A, "quantity": {"kind": "constant", "amount": 2}}],
            "produces": [{"pool_id": POOL_B, "quantity": {"kind": "pending"}}]
        });
        let mut irreversible_entry = irreversible_display.clone();
        for side in ["consumes", "produces"] {
            irreversible_entry[side] = irreversible_business[side].clone();
        }
        let groups = serde_json::json!([{"id": "group_a", "title": {"en": "Group A"}}]);
        write_json(
            &game_root.join(STANDARD_PACK_CATALOG_FILE),
            &serde_json::json!({
                "schema_version": "actingcommand.pack-catalog.v1",
                "game": GAME,
                "groups": groups,
                "display": display,
                "packs": [
                    irreversible_entry,
                    {"package_id": PLAIN, "consumes": [], "produces": [{"pool_id": POOL_B}]}
                ]
            }),
        );

        let answer = r11_answer(&config);

        assert!(answer.warnings().is_empty(), "{:?}", answer.warnings());
        let rows = rows_by_package(&answer);
        assert_eq!(rows[IRREVERSIBLE]["ui"], irreversible_display);
        assert_eq!(rows[IRREVERSIBLE]["display"], display);
        assert_eq!(rows[IRREVERSIBLE]["catalog"], irreversible_business);
        assert_eq!(
            rows[IRREVERSIBLE]["task_ids"],
            serde_json::json!(["fixture.one"])
        );
        assert_eq!(rows[PLAIN].get("ui"), None, "no display: its id");
        assert_eq!(rows[PLAIN]["display"], display);
        assert_eq!(
            rows[PLAIN]["catalog"],
            serde_json::json!({"consumes": [], "produces": [{"pool_id": POOL_B}]})
        );
        assert_eq!(
            serde_json::to_value(answer.packs()).expect("encode the answer")["standard_packs"]["games"],
            serde_json::json!([{
                "game": GAME,
                "tables": [],
                "ui": {"groups": groups, "packs": [irreversible_display]},
                "display": display,
                "index": {
                    "producing": {POOL_B: [IRREVERSIBLE, PLAIN]},
                    "consuming": {POOL_A: [IRREVERSIBLE]}
                }
            }])
        );
    }

    /// PC-1, `packs` without the file and with only a leftover `ui.json`: the answer is the one
    /// without either, byte for byte, but for one warning, `standard_pack_ui_retired` naming the
    /// game and the file: the display is the fallback (no `ui`, `display` or `index` on the game,
    /// none of them or `catalog` on a row), since nothing reads `ui.json` any more.
    #[test]
    fn pc1_with_only_a_leftover_ui_json_the_display_falls_back_with_one_warning() {
        use crate::standard_pack_schedule_fixture::write_json;
        let root = TempDir::new().expect("tempdir");
        let (config, game_root) = pc1_install(root.path());
        let without = r11_answer(&config);
        assert!(without.warnings().is_empty(), "{:?}", without.warnings());
        let without_line = serde_json::to_string(without.packs()).expect("encode the answer");
        assert_eq!(
            serde_json::to_value(without.packs()).expect("encode the answer")["standard_packs"]["games"],
            serde_json::json!([{"game": GAME, "tables": []}])
        );
        for row in rows_by_package(&without).values() {
            for member in ["ui", "display", "catalog"] {
                assert_eq!(row.get(member), None, "{member}: {row}");
            }
        }

        let ui = game_root.join(STANDARD_PACK_RETIRED_UI_FILE);
        write_json(
            &ui,
            &serde_json::json!({
                "schema_version": "actingcommand.ui.v1",
                "game": GAME,
                "groups": [{"id": "group_a", "title": {"en": "Group A"}}],
                "packs": [{"package_id": PLAIN, "title": {"en": "Plain"},
                           "summary": {"en": "A fixture package."}, "group": "group_a"}],
                "display": {"aspect_ratios": ["16:9"]}
            }),
        );
        let leftover = r11_answer(&config);

        assert_eq!(
            serde_json::to_string(leftover.packs()).expect("encode the answer"),
            without_line,
            "the answer but its warning is the one without the file"
        );
        let base = Path::new(&leftover.packs().source().config)
            .parent()
            .expect("the configuration's folder")
            .to_path_buf();
        let warnings = leftover.warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].is(SharedCode::StandardPackUiRetired),
            "{warnings:?}"
        );
        assert_eq!(warnings[0].value("game"), Some(&Value::from(GAME)));
        assert_eq!(
            warnings[0].value("path"),
            Some(&Value::from(
                base.join("packages")
                    .join(GAME)
                    .join(STANDARD_PACK_RETIRED_UI_FILE)
                    .display()
                    .to_string()
            ))
        );
    }

    /// Workflow #434 LAB-7 (what actingctl's retired R-11 test 6 held beside the rows, its
    /// refused game root): a `pack-catalog.json` whose entry names a package the bundle does not
    /// register is refused whole. The answer is the one without the file, byte for byte, the rows
    /// keeping `irreversible` and `task_ids`, but for one warning, `standard_pack_root_invalid`
    /// naming the game, the file, `package_not_listed` and the entry's `package_id`.
    #[test]
    fn lab7_a_catalog_naming_an_unregistered_package_is_one_warning_and_the_rows_stay() {
        use crate::standard_pack_schedule_fixture::write_json;
        let root = TempDir::new().expect("tempdir");
        let (config, game_root) = pc1_install(root.path());
        let without = r11_answer(&config);
        assert!(without.warnings().is_empty(), "{:?}", without.warnings());
        let without_line = serde_json::to_string(without.packs()).expect("encode the answer");

        write_json(
            &game_root.join(STANDARD_PACK_CATALOG_FILE),
            &serde_json::json!({
                "schema_version": "actingcommand.pack-catalog.v1",
                "game": GAME,
                "packs": [{"package_id": "fixture.absent", "title": {"en": "Absent"},
                           "summary": {"en": "Not in the bundle."},
                           "consumes": [], "produces": []}]
            }),
        );
        let refused = r11_answer(&config);

        assert_eq!(
            serde_json::to_string(refused.packs()).expect("encode the answer"),
            without_line,
            "the answer but its warning is the one without the file"
        );
        let rows = rows_by_package(&refused);
        assert_eq!(rows[IRREVERSIBLE]["irreversible"], Value::Bool(true));
        assert_eq!(
            rows[IRREVERSIBLE]["task_ids"],
            serde_json::json!(["fixture.one"])
        );
        assert_eq!(rows[PLAIN]["irreversible"], Value::Bool(false));
        let base = Path::new(&refused.packs().source().config)
            .parent()
            .expect("the configuration's folder")
            .to_path_buf();
        let warnings = refused.warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].is(SharedCode::StandardPackRootInvalid),
            "{warnings:?}"
        );
        assert_eq!(warnings[0].value("game"), Some(&Value::from(GAME)));
        assert_eq!(
            warnings[0].value("path"),
            Some(&Value::from(
                base.join("packages")
                    .join(GAME)
                    .join(STANDARD_PACK_CATALOG_FILE)
                    .display()
                    .to_string()
            ))
        );
        assert_eq!(
            warnings[0].value("standard_pack_problem"),
            Some(&Value::from("package_not_listed"))
        );
        assert_eq!(
            warnings[0].value("json_pointer"),
            Some(&Value::from("/packs/0/package_id"))
        );
    }

    /// Workflow #515 CATALOG-LOUD (the coordinator's work order of 12-17, the tools' tests): the
    /// R-11 fixture's game root with its `schedule.json` declaring 1 025 pools, one past the
    /// catalog's 1 024 (`limit_exceeded` at `/pools`, which names no game): the composition is
    /// refused as a whole. `packs` lists no composed row and warns of it exactly once, naming no
    /// game: `policy_catalog_compile_failed` with `count` 1 (the bound instance), caused by
    /// `limit_exceeded` with `count` 1 025 and `limit_count` 1 024; no `standard_pack_root_invalid`
    /// (before, one naming the game and its `schedule.json`).
    #[test]
    fn catalog_loud_a_refusal_as_a_whole_is_one_warning_naming_no_game() {
        use crate::standard_pack_schedule_fixture::write_json;
        let root = TempDir::new().expect("tempdir");
        let config = r11_install(
            root.path(),
            &[(
                GAME,
                vec![("fixture.one", PLAIN, Some(plain_control(PLAIN)))],
            )],
            &[("node-a", GAME)],
        );
        let path = root
            .path()
            .join("packages")
            .join(GAME)
            .join(STANDARD_PACK_SCHEDULE_FILE);
        let mut schedule: Value =
            serde_json::from_slice(&fs::read(&path).expect("schedule.json")).expect("JSON");
        schedule["pools"] = Value::Array(
            (0..1025)
                .map(|index| fixture_pool(&format!("pool.fixture_x{index:04}")))
                .collect(),
        );
        write_json(&path, &schedule);

        let answer = r11_answer(&config);

        assert_eq!(installation_rows(&answer), serde_json::json!([]));
        let warnings = answer.warnings();
        assert!(
            !warnings
                .iter()
                .any(|warning| warning.is(SharedCode::StandardPackRootInvalid)),
            "{warnings:?}"
        );
        let refused = warnings
            .iter()
            .filter(|warning| warning.is(SharedCode::PolicyCatalogCompileFailed))
            .collect::<Vec<_>>();
        assert_eq!(refused.len(), 1, "{warnings:?}");
        assert_eq!(refused[0].value("game"), None, "{warnings:?}");
        assert_eq!(refused[0].value("count"), Some(&Value::from(1)));
        let causes = refused[0]
            .causes()
            .iter()
            .map(|link| {
                (
                    link.relation().as_str().to_owned(),
                    link.outcome().code().as_str().to_owned(),
                    Value::Object(link.outcome().values().clone()),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            causes,
            [(
                "caused_by".to_owned(),
                "limit_exceeded".to_owned(),
                serde_json::json!({"count": 1025, "limit_count": 1024})
            )]
        );
    }
}
