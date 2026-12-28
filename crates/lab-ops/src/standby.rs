// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby (since 0.12.193; `contracts/lab-two-entries.md` §9.3, "The standby
//! package"; what the package is and does: `contracts/runtime-config.md`, "The standby package"):
//! the core rows by which a person names the package an idle application rests by.
//!
//! - `standby [<instance>] [--all]` only reads: of each application the package in effect, its
//!   `idle.action` and whether it ever rests under it, and the packages it may name. The Runtime is
//!   asked for its status and for the applications' own configuration facts alone; the packages are
//!   read from the disk, as `packs` reads them, by the reader the program hands over
//!   ([`set_package_reader`]), which asks the judgement the Runtime refuses a package by.
//! - `standby set <instance> --package <package_id>` sends one `ConfigureSettings` with every key it
//!   takes: the package, and `idle.action` `return_home` where the action in effect never rests the
//!   application ([`NEVER_RESTS`]). Whether the package may be one is the Runtime's answer.
//! - `standby clear <instance>` returns the package's key to the configuration file's value, none as
//!   a rule, and leaves `idle.action` as it is.
//! - `standby packages --root <dir>` (since 0.12.200) lists the registered standby packages of one
//!   game root, read by the same reader, where no Runtime runs and nothing is installed or configured
//!   yet ([`packages`]); it reads no install root, no state root and no configuration.
//!
//! Both changes carry the version the settings were read at when the caller gives none, so that what
//! is written was decided on what is in effect, and answer each key with what it was and is.

use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem};
use crate::core_reads::ROOT_FLAG;
use crate::instance_selector::{self, SelectorMiss};
use crate::packs::{self, StandardPackSources};
use crate::runtime_facts;
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX, ConfigParameterSource, ConfigSettingChange, FactScalar,
    FactValue, RuntimeFactRecord, RuntimeFactScope, config_instance_parameters_fact_key,
};
use actingcommand_policy::StandardPackBinding;
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use actingcommand_runtime_config::performance::presets;
use actingcommand_runtime_config::{DEVICE_KIND, idle, instance_key};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;
use std::sync::OnceLock;

/// The row that reads.
pub const ROW: &str = "standby";
/// The row that lists a game root's packages without a Runtime.
pub const PACKAGES_ROW: &str = "standby packages";
/// What [`packages`] leaves to the Runtime, which refuses a package for it once an instruction names
/// one: whether the application is of the root's game and of the server (`game_unknown`,
/// `other_server`), and whether the recognition models a package needs are installed
/// (`package_unreadable`). Every other rule is judged.
const NOT_JUDGED: [&str; 2] = ["application_game", "models_installed"];
/// The developer text of a program that hands over no package reader.
pub const NO_READER_TEXT: &str = "this program reads no packages; actinglab serves the row";
/// The value of `idle.action` under which an application rests and nothing closes it.
const RETURN_HOME: &str = "return_home";
/// The value that rests an application or closes it, by the gap to its next work.
const AUTO: &str = "auto";
/// The values of `idle.action` under which an application never rests, so that no standby package
/// would ever run: `standby set` writes [`RETURN_HOME`] over them and leaves the others.
pub const NEVER_RESTS: [&str; 3] = ["none", "close_app", "stop_emulator"];
/// The device kind whose applications rest under [`RETURN_HOME`] alone.
const HANDSET: &str = "handset";
/// How the Runtime answers a cleared setting that has no value, its source the default.
const NO_VALUE: &str = "null";

/// What the package reader lists for the applications of one game and server.
#[derive(Debug, Clone, Default)]
pub struct Listed {
    /// Why none can be listed, a word of the vocabulary `standby_problem`.
    pub problem: Option<&'static str>,
    /// The packages a person may name.
    pub fit: Vec<Value>,
    /// The registered packages that may not be one, each with its `standby_problem`.
    pub unfit: Vec<Value>,
    /// The files and packages that did not read.
    pub warnings: Vec<Outcome>,
}

/// Lists the registered standby packages of the game and server a configuration binds an
/// application to, below the standard-pack root. It reads and judges packages with the execution
/// kernel, which this crate does not depend on: the program hands it over, as it hands over the
/// overview's `watchdog` block (`overview::set_watchdog_block`).
pub type PackageReader = fn(Option<&Path>, Option<&StandardPackBinding>) -> Listed;

static PACKAGE_READER: OnceLock<PackageReader> = OnceLock::new();

/// Hands the package reader to this process, once; `false` when one was handed over already (that
/// one stays).
pub fn set_package_reader(reader: PackageReader) -> bool {
    PACKAGE_READER.set(reader).is_ok()
}

/// The package reader of this process.
pub(crate) fn package_reader() -> Option<PackageReader> {
    PACKAGE_READER.get().copied()
}

/// Why a row answered nothing.
#[derive(Debug)]
pub enum Failure {
    /// The selector names no application of the Runtime's status, or more than one.
    Selector {
        miss: SelectorMiss,
        selector: String,
    },
    /// The Runtime refused a request (its receipt's outcome on top), or did not answer.
    Runtime(RuntimeClientError),
    /// The facts hold no configuration of an application, or no `idle.action` of it.
    Missing,
    /// A row of that configuration does not read back.
    Unreadable,
}

impl Failure {
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Selector { miss, selector } => miss.outcome(selector),
            Self::Runtime(error) => error.outcome(),
            Self::Missing => Outcome::new(ActingctlCode::ConfigFactsMissing),
            Self::Unreadable => Outcome::new(SanitizationCode::InvalidFactSnapshotRecord),
        }
    }
}

/// One application's settings in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub instance_alias: String,
    pub instance_id: String,
    /// The package it rests by; none: its game's return-home package.
    pub standby_package: Option<String>,
    pub idle_action: String,
    /// Whether its device is a handset.
    handset: bool,
}

impl Settings {
    /// Whether the Runtime ever rests the application, and so runs its standby package:
    /// `idle.action` `return_home`, or `auto` but on a handset.
    pub fn rests(&self) -> bool {
        self.idle_action == RETURN_HOME || (self.idle_action == AUTO && !self.handset)
    }

    fn members(&self) -> Map<String, Value> {
        cli_line::members(
            json!({
                "instance_alias": self.instance_alias,
                "instance_id": self.instance_id,
                "standby_package": self.standby_package,
                "idle_action": self.idle_action,
                "rests": self.rests(),
            }),
            ROW,
        )
    }
}

/// The settings of the applications read, and the version they were read at (absent while the
/// Runtime fills none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsRead {
    pub config_version: Option<u64>,
    pub instances: Vec<Settings>,
}

/// The settings of the application `selector` names, or of every one: a status read, then the
/// applications' own configuration facts.
pub fn read(client: &RuntimeClient, selector: Option<&str>) -> Result<SettingsRead, Failure> {
    let status = client.status().map_err(Failure::Runtime)?;
    let named = match selector {
        Some(selector) => vec![
            instance_selector::select(status.instances(), selector).map_err(|miss| {
                Failure::Selector {
                    miss,
                    selector: selector.to_owned(),
                }
            })?,
        ],
        None => status.instances().iter().collect(),
    };
    let named = named
        .into_iter()
        .map(|instance| {
            let id = json!(instance.instance_id());
            (
                instance.instance_alias().to_owned(),
                id.as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    let prefix = match (selector, named.as_slice()) {
        (Some(_), [(_, id)]) => config_instance_parameters_fact_key(id),
        _ => CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX.to_owned(),
    };
    let facts = runtime_facts::read_as(client, &[prefix], &runtime_facts::program_reading())
        .map_err(Failure::Runtime)?;
    let instances = named
        .into_iter()
        .map(|(alias, id)| settings_of(&facts.snapshot.records, alias, id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(SettingsRead {
        config_version: facts.config_version,
        instances,
    })
}

/// The settings of the application `alias`, whose registry id is `id`, from its own configuration
/// fact.
fn settings_of(
    records: &[RuntimeFactRecord],
    alias: String,
    id: String,
) -> Result<Settings, Failure> {
    let key = config_instance_parameters_fact_key(&id);
    let record = records
        .iter()
        .find(|record| record.scope == RuntimeFactScope::Runtime && record.key == key)
        .ok_or(Failure::Missing)?;
    let FactValue::RecordList(rows) = &record.value else {
        return Err(Failure::Unreadable);
    };
    let parameters = rows
        .iter()
        .map(|row| presets::parameter_of_row(row).ok_or(Failure::Unreadable))
        .collect::<Result<Vec<_>, _>>()?;
    let in_effect = |member: &str| {
        let key = instance_key(&id, member);
        parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .and_then(|parameter| text_in_effect(&parameter.value, parameter.source))
    };
    let standby_package = in_effect(idle::STANDBY_PACKAGE);
    let idle_action = in_effect(idle::ACTION).ok_or(Failure::Missing)?;
    let handset = in_effect(DEVICE_KIND).as_deref() == Some(HANDSET);
    Ok(Settings {
        instance_alias: alias,
        instance_id: id,
        standby_package,
        idle_action,
        handset,
    })
}

/// A text setting's value in effect; `None` for one without a value.
fn text_in_effect(value: &FactScalar, source: ConfigParameterSource) -> Option<String> {
    match value {
        FactScalar::String(text)
            if text == NO_VALUE && source == ConfigParameterSource::Default =>
        {
            None
        }
        FactScalar::String(text) => Some(text.clone()),
        _ => None,
    }
}

/// The answer of `standby`: `{config_version?, instances, warnings?}`, each application its settings,
/// the game and server the selected configuration binds it to, the packages it may name
/// (`packages`), how many registered ones it may not (`unfit_total`) and with `all` those too, each
/// with its word (`unfit`); `packages_problem` says why none could be listed. A game root is read
/// once for all applications of its game and server.
pub fn answer(
    read: &SettingsRead,
    sources: &StandardPackSources,
    reader: PackageReader,
    all: bool,
) -> Map<String, Value> {
    let mut listings = BTreeMap::<Option<(String, String)>, Listed>::new();
    let mut instances = Vec::new();
    for settings in &read.instances {
        let binding = sources.bindings.get(&settings.instance_alias);
        let listed = listings
            .entry(binding.map(|binding| (binding.game_id.clone(), binding.server_id.clone())))
            .or_insert_with(|| reader(sources.root.as_deref(), binding));
        let mut row = settings.members();
        if let Some(binding) = binding {
            row.insert("game_id".to_owned(), json!(binding.game_id));
            row.insert("server_id".to_owned(), json!(binding.server_id));
        }
        if let Some(problem) = listed.problem {
            row.insert("packages_problem".to_owned(), json!(problem));
        }
        row.insert("packages".to_owned(), Value::Array(listed.fit.clone()));
        row.insert("unfit_total".to_owned(), json!(listed.unfit.len()));
        if all {
            row.insert("unfit".to_owned(), Value::Array(listed.unfit.clone()));
        }
        instances.push(Value::Object(row));
    }
    let mut answer = Map::new();
    if let Some(version) = read.config_version {
        answer.insert("config_version".to_owned(), json!(version));
    }
    answer.insert("instances".to_owned(), Value::Array(instances));
    let warnings = listings
        .values()
        .flat_map(|listed| &listed.warnings)
        .map(cli_line::warning)
        .collect::<Vec<_>>();
    if !warnings.is_empty() {
        answer.insert("warnings".to_owned(), Value::Array(warnings));
    }
    answer
}

/// The answer of `standby packages`: `{servers, not_judged, warnings?}`, of the game root at `root`,
/// its directory named as its game, as the Runtime finds one: for each server the root lists packages
/// of, the members `standby --all` answers of an application bound to it (`game_id`, `server_id`,
/// `packages`, `unfit_total`, `unfit`), listed by the same `reader`; both lists are empty for a
/// server the root registers none for. `not_judged` is [`NOT_JUDGED`]. A path that holds no game root
/// (a container that is not unpacked too) is refused as [`ROOT_FLAG`] `unusable`; a root whose files
/// do not read, by the file's own refusal; a package that does not read is a warning.
pub fn packages(root: &Path, reader: PackageReader) -> Result<Map<String, Value>, Outcome> {
    let unusable = || cli_line::usage_invalid(Some(ROOT_FLAG), ArgumentProblem::Unusable);
    let root = std::path::absolute(root).map_err(|_| unusable())?;
    let (Some(roots), Some(game)) = (root.parent(), root.file_name().and_then(OsStr::to_str))
    else {
        return Err(unusable());
    };
    let mut servers = Vec::new();
    let mut warnings = Vec::new();
    for server_id in packs::game_servers(&root, game)?.ok_or_else(unusable)? {
        let binding = StandardPackBinding {
            game_id: game.to_owned(),
            server_id,
        };
        let listed = reader(Some(roots), Some(&binding));
        if listed.problem.is_some() {
            return Err(listed.warnings.into_iter().next().unwrap_or_else(unusable));
        }
        servers.push(json!({
            "game_id": binding.game_id,
            "server_id": binding.server_id,
            "packages": listed.fit,
            "unfit_total": listed.unfit.len(),
            "unfit": listed.unfit,
        }));
        warnings.extend(listed.warnings.iter().map(cli_line::warning));
    }
    let mut answer = cli_line::members(
        json!({"servers": servers, "not_judged": NOT_JUDGED}),
        PACKAGES_ROW,
    );
    if !warnings.is_empty() {
        answer.insert("warnings".to_owned(), Value::Array(warnings));
    }
    Ok(answer)
}

/// `standby set`: `package_id` as the standby package of the application `selector` names, and
/// `idle.action` [`RETURN_HOME`] over one of [`NEVER_RESTS`], in one request.
pub fn set(
    client: &RuntimeClient,
    selector: &str,
    package_id: &str,
    expected_version: Option<u64>,
) -> Result<Map<String, Value>, Failure> {
    change(client, selector, expected_version, |settings| {
        let mut changes = vec![(idle::STANDBY_PACKAGE, Some(json!(package_id)))];
        if NEVER_RESTS.contains(&settings.idle_action.as_str()) {
            changes.push((idle::ACTION, Some(json!(RETURN_HOME))));
        }
        changes
    })
}

/// `standby clear`: the key of the standby package of the application `selector` names, alone.
pub fn clear(
    client: &RuntimeClient,
    selector: &str,
    expected_version: Option<u64>,
) -> Result<Map<String, Value>, Failure> {
    change(client, selector, expected_version, |_| {
        vec![(idle::STANDBY_PACKAGE, None)]
    })
}

/// One `ConfigureSettings` of the members `changes` decides on the settings in effect of the
/// application `selector` names, all of them or none, compared with `expected_version`, else with
/// the version those settings were read at. The answer is `{instance_alias, instance_id,
/// standby_package, idle_action, rests, changes: [{key, from, to}], config_version?}`, the settings
/// as they are in effect afterwards.
fn change(
    client: &RuntimeClient,
    selector: &str,
    expected_version: Option<u64>,
    changes: impl FnOnce(&Settings) -> Vec<(&'static str, Option<Value>)>,
) -> Result<Map<String, Value>, Failure> {
    let SettingsRead {
        config_version,
        instances,
    } = read(client, Some(selector))?;
    let mut settings = instances.into_iter().next().ok_or(Failure::Missing)?;
    let requested = changes(&settings)
        .into_iter()
        .map(|(member, value)| ConfigSettingChange {
            key: instance_key(&settings.instance_id, member),
            value,
        })
        .collect();
    let configured = client
        .configure_settings(requested, expected_version.or(config_version))
        .map_err(Failure::Runtime)?;
    let standby_key = instance_key(&settings.instance_id, idle::STANDBY_PACKAGE);
    let action_key = instance_key(&settings.instance_id, idle::ACTION);
    let mut changed = Vec::new();
    for setting in &configured.settings {
        let to = text_in_effect(&setting.value, setting.source);
        let from = if setting.key == standby_key {
            std::mem::replace(&mut settings.standby_package, to.clone())
        } else if setting.key == action_key {
            to.clone()
                .map(|action| std::mem::replace(&mut settings.idle_action, action))
        } else {
            continue;
        };
        changed.push(json!({"key": setting.key, "from": from, "to": to}));
    }
    let mut answer = settings.members();
    answer.insert("changes".to_owned(), Value::Array(changed));
    if let Some(version) = configured.config_version {
        answer.insert("config_version".to_owned(), json!(version));
    }
    Ok(answer)
}
