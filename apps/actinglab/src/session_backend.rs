// SPDX-License-Identifier: AGPL-3.0-only

//! #402 HS-L (design `rd-1031/backend-switch/model-backend-switch.md` §2.2, §3.1 and §7 row HS-L;
//! register §1.275): the Lab's entry to an instance's touch and capture backends, the one setting
//! the CLI, MCP and the console change too.
//!
//! - `--instance <alias> session backend [--touch <name>] [--capture <name>] [--clear]` sends one
//!   `ConfigureSettings` on the Lab channel (with `via` when a counter forwarded the work), through
//!   the `runtime-client` call the CLI uses, which takes the receipt wait of a backend key itself.
//!   The request carries the instance's backend keys the line names, both in the one request
//!   when both are named; `--clear` returns both to the file's values, which is itself a switch.
//!   The answer is the receipt: each changed key in effect and the settings' `config_version`. A
//!   refusal is the Runtime's outcome with its problem word, and the command exits non-zero.
//! - There is no Lab-only backend: the Runtime keeps one state per instance (Alice 10-07).
//! - The Lab keeps no Runtime frame between two commands: every online `do` observes the
//!   instance before it presses (the Lab operation's before frame), so after a switch no frame of
//!   the closed session is pressed on; a frame reference a client still holds from it is refused
//!   `input_frame_unavailable` by the Runtime.
//! - The instance listing's `runtime_backends` column: the backends in effect as the Runtime
//!   reports them (each instance's own `config.parameters.instance.<instance id>`, Workflow #515
//!   INSTANCE-FACTS), never the Lab file's.
//! - #479 TPL-LIVE: the template allowance in effect for an instance, read from the Runtime the
//!   same way ([`instance_templates`]), which the Lab's live forms that judge templates on the
//!   Runtime's frames themselves judge under. Workflow #392 DA-2b-C1b: with it, from the same
//!   reads, the instance's own display layout rule ([`instance_live_settings`]). Workflow #392 (the
//!   coordinator's rulings of 12-05, items 5 and 6, and of 12-06): with them its template variants
//!   in effect, and, of a Runtime whose manifest declares `runtime-client` 22 or later, the
//!   connection the forms ask the rule each frame is judged under on ([`LiveRule`]).

use crate::state_roots::runtime_state_root;
use crate::{CliError, CliOutcome, ErrorKind, FlagArgs, GlobalOptions, runtime_slice_cli};
use actingcommand_contract::{
    CONFIG_PARAMETERS_FACT_PREFIX, ConfigSettingChange, FactScalar, FactValue, InstanceId,
    RuntimeFactScope, config_instance_parameters_fact_key,
};
use actingcommand_lab_ops::runtime_facts;
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError, RuntimeFactRead};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The two members of an instance's backend keys, `instance.<instance id>.<member>`.
const TOUCH_MEMBER: &str = "touch_backend";
const CAPTURE_MEMBER: &str = "capture_backend";
/// The options `session backend` takes besides the global `--instance`.
const OPTIONS: [&str; 3] = ["--touch", "--capture", "--clear"];
/// The Runtime's refusals of a request's own keys or values, reported as a validation failure
/// (exit 2); every other refusal is the instance's (exit 4).
const REQUEST_REFUSALS: [&str; 3] = [
    "config_value_invalid",
    "config_key_unknown",
    "config_key_not_settable",
];
/// The outcome values a refusal's details repeat beside the whole outcome.
const REFUSAL_VALUES: [&str; 3] = [
    "config_key",
    "config_value_problem",
    "backend_switch_problem",
];

/// What one `session backend` line asks for.
struct BackendChange {
    touch: Option<String>,
    capture: Option<String>,
    clear: bool,
}

impl BackendChange {
    /// The line's options: `--touch <name>` and `--capture <name>` (one or both, each once), or
    /// `--clear` alone. A backend name is the Runtime's to judge (`config_value_invalid`).
    fn parse(args: &[String]) -> CliOutcome<Self> {
        let flags = FlagArgs::parse(args)?;
        if let Some(word) = flags.positionals.first() {
            return Err(CliError::usage(format!(
                "session backend takes no positional argument, got {word}"
            )));
        }
        if let Some(option) = flags
            .flags
            .keys()
            .find(|option| !OPTIONS.contains(&option.as_str()))
        {
            return Err(CliError::usage(format!(
                "session backend does not take {option}; it takes --touch <name>, \
                 --capture <name> or --clear"
            )));
        }
        if let Some(option) = OPTIONS.iter().find(|option| flags.count(option) > 1) {
            return Err(CliError::usage(format!("{option} may be given once")));
        }
        let named = |option: &str| match flags.optional(option) {
            Some(value) if value == "true" => {
                Err(CliError::usage(format!("{option} requires a backend name")))
            }
            value => Ok(value),
        };
        let touch = named("--touch")?;
        let capture = named("--capture")?;
        let clear = match flags.optional("--clear") {
            None => false,
            Some(value) if value == "true" => true,
            Some(value) => {
                return Err(CliError::usage(format!(
                    "--clear takes no value, got {value}"
                )));
            }
        };
        match (clear, touch.is_some() || capture.is_some()) {
            (true, true) => Err(CliError::usage(
                "--clear returns both backend keys to the file's values; it takes neither \
                 --touch nor --capture",
            )),
            (false, false) => Err(CliError::usage(
                "session backend requires --touch <name>, --capture <name> or --clear",
            )),
            _ => Ok(Self {
                touch,
                capture,
                clear,
            }),
        }
    }

    /// The changes of the one request for the instance whose id is `instance`: the touch key
    /// first, then the capture key; `--clear` names both without a value.
    fn changes(&self, instance: &str) -> Vec<ConfigSettingChange> {
        let key = |member: &str| backend_key(instance, member);
        if self.clear {
            return [TOUCH_MEMBER, CAPTURE_MEMBER]
                .into_iter()
                .map(|member| ConfigSettingChange {
                    key: key(member),
                    value: None,
                })
                .collect();
        }
        [(TOUCH_MEMBER, &self.touch), (CAPTURE_MEMBER, &self.capture)]
            .into_iter()
            .filter_map(|(member, name)| {
                name.as_ref().map(|name| ConfigSettingChange {
                    key: key(member),
                    value: Some(Value::String(name.clone())),
                })
            })
            .collect()
    }

    fn shown(&self) -> Value {
        json!({"touch": self.touch, "capture": self.capture, "clear": self.clear})
    }
}

/// `instance.<instance id>.<member>`, one of an instance's two backend keys.
fn backend_key(instance: &str, member: &str) -> String {
    format!("instance.{instance}.{member}")
}

/// `session backend`: the instance's backend change, one `ConfigureSettings`, refused under
/// `--dry-run` before any Runtime connection.
pub(super) fn run_session_backend(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    let change = BackendChange::parse(args)?;
    let alias = global
        .instance
        .clone()
        .filter(|alias| !alias.trim().is_empty())
        .ok_or_else(|| {
            CliError::usage(
                "session backend requires --instance <alias>, the Runtime instance whose \
                 backends change",
            )
        })?;
    crate::dry_run_gate::refuse(
        global,
        "session backend",
        Some("session instance list"),
        json!({"instance": alias, "change": change.shown()}),
    )?;
    let client = RuntimeClient::connect(crate::lab_client_config(runtime_state_root()?))
        .map_err(runtime_slice_cli::map_runtime_error)?;
    let status = client
        .status()
        .map_err(runtime_slice_cli::map_runtime_error)?;
    let registered = status
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == alias)
        .ok_or_else(|| {
            CliError::instance(format!("the Runtime has no registered instance {alias}"))
        })?;
    let instance_id = instance_id_text(&registered.instance_id())?;
    match client.configure_settings(change.changes(&instance_id), None) {
        Ok(configured) => {
            let settings = serde_json::to_value(configured.settings).map_err(|error| {
                CliError::device(format!("failed to encode the Runtime's settings: {error}"))
            })?;
            Ok(json!({
                "instance": alias,
                "instance_id": instance_id,
                "settings": settings,
                "config_version": configured.config_version,
            }))
        }
        Err(error) => Err(refusal(&alias, error)),
    }
}

/// The Runtime refused the change with a receipt: its top code is the error's code, its problem
/// word and key are repeated in the details beside the whole outcome and the receipt's state. A
/// failure without a receipt (the Runtime unreachable, the receipt never read) is mapped as every
/// Runtime-backed Lab command maps it.
fn refusal(alias: &str, error: RuntimeClientError) -> CliError {
    let Some(outcome) = error.receipt_outcome() else {
        return runtime_slice_cli::map_runtime_error(error);
    };
    let code = outcome.code().as_str().to_owned();
    let mut details = Map::new();
    details.insert("instance".to_owned(), json!(alias));
    details.insert("outcome".to_owned(), json!(code));
    for key in REFUSAL_VALUES {
        if let Some(value) = outcome.value(key) {
            details.insert(key.to_owned(), value.clone());
        }
    }
    if let Some(receipt) = error.received_receipt() {
        details.insert("receipt_state".to_owned(), json!(receipt.state()));
    }
    match serde_json::to_value(outcome) {
        Ok(value) => details.insert("runtime_outcome".to_owned(), value),
        Err(encode) => details.insert(
            "runtime_outcome_unencoded".to_owned(),
            json!(encode.to_string()),
        ),
    };
    let problem = ["config_value_problem", "backend_switch_problem"]
        .into_iter()
        .find_map(|key| outcome.value(key).and_then(Value::as_str));
    let message = match problem {
        Some(problem) => {
            format!("the Runtime refused the backend change of {alias}: {code} ({problem})")
        }
        None => format!("the Runtime refused the backend change of {alias}: {code}"),
    };
    let class = if REQUEST_REFUSALS.contains(&code.as_str()) {
        ErrorKind::UsageValidation
    } else {
        ErrorKind::DeviceInstance
    };
    CliError::new(class, code, message, &[]).with_details(Value::Object(details))
}

/// #479 TPL-LIVE (`contracts/runtime-config.md`, "Template allowance", "Live"): the template
/// allowance in effect for the Runtime instance `alias`, which a Lab form that captures its frames
/// through the Runtime and judges templates on them itself judges under: `Status` names the
/// instance's registry id and `RuntimeFactSnapshot` its configuration in effect
/// (its own `config.parameters.instance.<instance id>`), read by the configuration's own reading
/// (`actingcommand_lab::instance_template_allowance`), so that it is the value the Runtime
/// prepares the instance's runs and observations with. Two general reads on the Lab channel, which
/// record nothing. It is never read as none when it cannot be read: a Runtime that does not answer
/// is mapped as every Runtime-backed Lab command maps it, an alias the Runtime has not registered
/// is `instance_not_found`, and a fact that does not read back or a value the key does not take is
/// the reading's own refusal (`invalid_fact_snapshot_record`, `config_value_invalid` with the key,
/// its problem and range in `details`). Workflow #392 (`contracts/runtime-config.md`, "Template
/// variants", "Live"): with it, from the same reads, the instance's template variants in effect, in
/// order (`actingcommand_lab::instance_template_variants`), none where the facts hold no row of the
/// key (the instance names none, or the Runtime does not know the key), refused as the allowance is
/// when they cannot be read.
pub(super) fn instance_templates(
    alias: &str,
) -> CliOutcome<(
    actingcommand_recognition_pack::TemplateAllowance,
    Vec<String>,
    bool,
)> {
    let (_, instance_id, facts) = instance_configuration(alias)?;
    Ok((
        template_allowance_of(alias, &facts, &instance_id)?,
        template_variants_of(alias, &facts, &instance_id)?,
        smoothed_retry_of(alias, &facts)?,
    ))
}

/// What a Lab form that judges the Runtime's frames of an instance itself reads of the instance
/// ([`instance_live_settings`]).
pub(super) struct LiveSettings {
    /// #479 TPL-LIVE: its template allowance in effect.
    pub(super) allowance: actingcommand_recognition_pack::TemplateAllowance,
    /// Workflow #392: its template variants in effect, in order; none for an instance that names
    /// none, and on a Runtime that does not know the key.
    pub(super) variants: Vec<String>,
    /// Workflow #392 RM-1: whether the Runtime compares a template a second time on a resampled
    /// frame (`execution.smoothed_retry.enabled` in effect); off on a Runtime that does not know
    /// the key.
    pub(super) smoothed_retry: bool,
    /// Where each frame set's display layout rule is learnt from.
    pub(super) rule: LiveRule,
}

/// Workflow #392 (the coordinator's rulings of 12-05, items 5 and 6, and of 12-06;
/// `contracts/display-adapter.md` section 11, "The rule in effect"): where a Lab form that judges
/// the Runtime's frames itself learns whether each frame set maps onto its package's base.
pub(super) enum LiveRule {
    /// A Runtime whose installation's manifest declares `runtime-client` below 22 (or a program run
    /// from no installation, or one whose declaration cannot be read): the instance's own rule in
    /// effect as the Runtime's facts hold it (DA-2b-C1b), `None` when it declares none, judged on
    /// the Lab's side as before.
    Instance(Option<actingcommand_lab::InstanceDisplayRule>),
    /// A Runtime that declares 22 or later: asked how its own frame gate judges each frame set
    /// (`DisplayRuleView`), on the connection the settings were read on.
    Runtime(RuntimeClient),
}

/// Workflow #392 DA-2b-C1b (`contracts/display-adapter.md` section 11, "On a translation"):
/// [`instance_templates`] and, from the same `Status` and `RuntimeFactSnapshot`, the instance's
/// own display layout rule in effect (`instance.<id>.display_layout.*`, read by
/// `actingcommand_lab::instance_display_rule`), which a Lab form that evaluates the Runtime's
/// frames itself judges each frame under; `None` when the instance declares none. A rule that
/// does not read back is the reading's own refusal (`invalid_fact_snapshot_record`,
/// `config_value_invalid` with the key and its problem in `details`), never read as none.
/// Workflow #392 (the coordinator's rulings of 12-05, items 5 and 6): of a Runtime whose
/// installation's manifest declares `runtime-client` 22 or later
/// (`crate::runtime_revision::serves_display_rule_view`) the instance's rule is not read: the
/// forms ask the Runtime on the connection kept here ([`LiveRule::Runtime`]).
pub(super) fn instance_live_settings(alias: &str) -> CliOutcome<LiveSettings> {
    let (client, instance_id, facts) = instance_configuration(alias)?;
    let allowance = template_allowance_of(alias, &facts, &instance_id)?;
    let variants = template_variants_of(alias, &facts, &instance_id)?;
    let smoothed_retry = smoothed_retry_of(alias, &facts)?;
    let rule = if crate::runtime_revision::serves_display_rule_view() {
        LiveRule::Runtime(client)
    } else {
        let rule =
            actingcommand_lab::instance_display_rule(&facts, &instance_id).map_err(|refused| {
                CliError::new(
                    ErrorKind::DeviceInstance,
                    refused.code().as_str(),
                    format!(
                        "the display layout rule in effect for {alias} does not read back from \
                         the Runtime's configuration; nothing was captured or judged"
                    ),
                    &["instance"],
                )
                .with_details(Value::Object(refused.values().clone()))
            })?;
        LiveRule::Instance(rule)
    };
    Ok(LiveSettings {
        allowance,
        variants,
        smoothed_retry,
        rule,
    })
}

/// Workflow #392 RM-1 (`contracts/runtime-config.md`, "A second comparison on a resampled frame",
/// "Live"): whether the Runtime compares a template a second time on a resampled frame, as `facts`
/// holds its switch (`actingcommand_lab::runtime_smoothed_retry`), or the reading's refusal, as
/// [`template_allowance_of`] refuses an allowance that cannot be read; `alias` names the instance
/// whose form is refused.
fn smoothed_retry_of(
    alias: &str,
    facts: &actingcommand_contract::RuntimeFactSnapshot,
) -> CliOutcome<bool> {
    actingcommand_lab::runtime_smoothed_retry(facts).map_err(|refused| {
        CliError::new(
            ErrorKind::DeviceInstance,
            refused.code().as_str(),
            format!(
                "the switch of the second comparison on a resampled frame in effect for {alias} \
                 does not read back from the Runtime's configuration; nothing was captured or \
                 judged"
            ),
            &["instance"],
        )
        .with_details(Value::Object(refused.values().clone()))
    })
}

/// FACT-PREFIX fix round 1 (the independent review's B1; `contracts/runtime-fact-store.md`, "Read
/// operation"): the Runtime's configuration in effect, every `config.parameters.<section>` record
/// (the instances' and the execution's parameters the live forms read, the instances' backends the
/// listing reads), with the settings' version: one `RuntimeFactSnapshot` on `client` that the
/// Runtime keeps to that prefix when the manifest of the installation this program runs from
/// declares `runtime-client` 27 or later, so that a store whose whole image is over one frame still
/// answers; read whole and kept here otherwise (`lab_ops::runtime_facts`), a refusal past the frame
/// saying why the read was whole when that manifest could not say. The root is found by the
/// program's place alone (`cli_module::place::program_root`).
fn configuration_in_effect(client: &RuntimeClient) -> Result<RuntimeFactRead, RuntimeClientError> {
    runtime_facts::read_as(
        client,
        &[CONFIG_PARAMETERS_FACT_PREFIX],
        &runtime_facts::located_reading(crate::cli_module::place::program_root()),
    )
}

/// A connection to the Runtime, the registry id of its instance `alias` (`Status`) and the
/// Runtime's configuration in effect ([`configuration_in_effect`]): two general reads on the Lab
/// channel, which record nothing. A Runtime that does not answer is mapped as every Runtime-backed
/// Lab command maps it, and an alias the Runtime has not registered is `instance_not_found`.
fn instance_configuration(
    alias: &str,
) -> CliOutcome<(
    RuntimeClient,
    String,
    actingcommand_contract::RuntimeFactSnapshot,
)> {
    let client = RuntimeClient::connect(crate::lab_client_config(runtime_state_root()?))
        .map_err(runtime_slice_cli::map_runtime_error)?;
    let status = client
        .status()
        .map_err(runtime_slice_cli::map_runtime_error)?;
    let registered = status
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == alias)
        .ok_or_else(|| {
            CliError::instance(format!(
                "the Runtime has no registered instance {alias}, so the template allowance its \
                 frames are judged under cannot be read"
            ))
        })?;
    let instance_id = instance_id_text(&registered.instance_id())?;
    let facts = configuration_in_effect(&client)
        .map_err(runtime_slice_cli::map_runtime_error)?
        .snapshot;
    Ok((client, instance_id, facts))
}

/// Workflow #392: the template variants of the Runtime instance `alias`, whose registry id is
/// `instance_id`, as `facts` holds them (`actingcommand_lab::instance_template_variants`), or the
/// reading's refusal, as [`template_allowance_of`] refuses an allowance that cannot be read.
fn template_variants_of(
    alias: &str,
    facts: &actingcommand_contract::RuntimeFactSnapshot,
    instance_id: &str,
) -> CliOutcome<Vec<String>> {
    actingcommand_lab::instance_template_variants(facts, instance_id).map_err(|refused| {
        CliError::new(
            ErrorKind::DeviceInstance,
            refused.code().as_str(),
            format!(
                "the template variants in effect for {alias} do not read back from the \
                 Runtime's configuration; nothing was captured or judged"
            ),
            &["instance"],
        )
        .with_details(Value::Object(refused.values().clone()))
    })
}

/// The template allowance of the Runtime instance `alias`, whose registry id is `instance_id`, as
/// `facts` holds it (`actingcommand_lab::instance_template_allowance`), or the reading's refusal.
fn template_allowance_of(
    alias: &str,
    facts: &actingcommand_contract::RuntimeFactSnapshot,
    instance_id: &str,
) -> CliOutcome<actingcommand_recognition_pack::TemplateAllowance> {
    actingcommand_lab::instance_template_allowance(facts, instance_id).map_err(|refused| {
        CliError::new(
            ErrorKind::DeviceInstance,
            refused.code().as_str(),
            format!(
                "the template allowance in effect for {alias} does not read back from the \
                 Runtime's configuration; nothing was captured or judged"
            ),
            &["instance"],
        )
        .with_details(Value::Object(refused.values().clone()))
    })
}

/// The JSON text of a Runtime instance id, the `<instance id>` of its configuration keys.
fn instance_id_text(instance_id: &InstanceId) -> CliOutcome<String> {
    match serde_json::to_value(instance_id) {
        Ok(Value::String(text)) => Ok(text),
        Ok(other) => Err(CliError::device(format!(
            "a Runtime instance id encodes as {other}, not as a string"
        ))),
        Err(error) => Err(CliError::device(format!(
            "failed to encode a Runtime instance id: {error}"
        ))),
    }
}

/// One registered instance's two backend keys as the Runtime has them in effect.
struct InstanceBackends {
    instance_id: String,
    /// `touch_backend` and `capture_backend`, each `{value, source}`, or null when the Runtime
    /// reports no row of the key (a fixture, or a host started without a configuration).
    members: Map<String, Value>,
}

/// The backends in effect of the Runtime's registered instances, by alias, and the settings'
/// version they were read at.
struct RuntimeBackends {
    config_version: Option<u64>,
    instances: BTreeMap<String, InstanceBackends>,
}

/// #402 HS-L: the instance listing's read of the Runtime. A Runtime that cannot be read leaves the
/// listing as the file has it and says why (`runtime_backends_read`).
pub(super) struct RuntimeBackendRead(CliOutcome<RuntimeBackends>);

impl RuntimeBackendRead {
    /// Reads the Runtime of this process's state root now: `Status`, then `RuntimeFactSnapshot`
    /// with the settings' version (two general reads on the Lab channel, which record nothing).
    pub(super) fn now() -> Self {
        Self(read_runtime_backends())
    }

    /// The listing's `runtime_backends_read`: `{read: true, config_version}`, or
    /// `{read: false, error: {code, message}}` when the Runtime could not be read.
    pub(super) fn summary(&self) -> Value {
        match &self.0 {
            Ok(read) => json!({"read": true, "config_version": read.config_version}),
            Err(error) => json!({
                "read": false,
                "error": {"code": error.code, "message": error.message},
            }),
        }
    }

    /// The `runtime_backends` column of the listed instance `alias`: null when the Runtime was
    /// not read; `{registered: false}` when the Runtime has no instance of that alias; otherwise
    /// `{registered: true, instance_id, touch_backend, capture_backend}`.
    pub(super) fn column(&self, alias: &str) -> Value {
        let Ok(read) = &self.0 else {
            return Value::Null;
        };
        match read.instances.get(alias) {
            None => json!({"registered": false}),
            Some(backends) => {
                let mut column = backends.members.clone();
                column.insert("registered".to_owned(), Value::Bool(true));
                column.insert(
                    "instance_id".to_owned(),
                    Value::String(backends.instance_id.clone()),
                );
                Value::Object(column)
            }
        }
    }
}

fn read_runtime_backends() -> CliOutcome<RuntimeBackends> {
    let client = RuntimeClient::connect(crate::lab_client_config(runtime_state_root()?))
        .map_err(runtime_slice_cli::map_runtime_error)?;
    let status = client
        .status()
        .map_err(runtime_slice_cli::map_runtime_error)?;
    // FACT-PREFIX fix round 1 (B1): the configuration in effect alone, with its version.
    let RuntimeFactRead {
        snapshot,
        config_version,
        ..
    } = configuration_in_effect(&client).map_err(runtime_slice_cli::map_runtime_error)?;
    let mut instances = BTreeMap::new();
    for registered in status.instances() {
        let instance_id = instance_id_text(&registered.instance_id())?;
        // Workflow #515 INSTANCE-FACTS: the instance's own record of its parameters.
        let section = config_instance_parameters_fact_key(&instance_id);
        let rows: Vec<&BTreeMap<String, FactScalar>> = match snapshot
            .records
            .iter()
            .find(|record| record.scope == RuntimeFactScope::Runtime && record.key == section)
        {
            None => Vec::new(),
            Some(record) => match &record.value {
                FactValue::RecordList(rows) => rows.iter().collect(),
                _ => {
                    return Err(CliError::device(format!(
                        "the Runtime's {section} is not a record list"
                    )));
                }
            },
        };
        let mut members = Map::new();
        for member in [TOUCH_MEMBER, CAPTURE_MEMBER] {
            let key = backend_key(&instance_id, member);
            let row = rows.iter().find(
                |row| matches!(row.get("key"), Some(FactScalar::String(named)) if *named == key),
            );
            let in_effect = match row {
                None => Value::Null,
                Some(row) => json!({
                    "value": row_text(row.get("value"), &key)?,
                    "source": row_text(row.get("source"), &key)?,
                }),
            };
            members.insert(member.to_owned(), in_effect);
        }
        instances.insert(
            registered.instance_alias().to_owned(),
            InstanceBackends {
                instance_id,
                members,
            },
        );
    }
    Ok(RuntimeBackends {
        config_version,
        instances,
    })
}

/// A text member of the Runtime's row of `key`.
fn row_text(scalar: Option<&FactScalar>, key: &str) -> CliOutcome<String> {
    match scalar {
        Some(FactScalar::String(text)) => Ok(text.clone()),
        _ => Err(CliError::device(format!(
            "the Runtime's row of {key} carries no text value and source"
        ))),
    }
}
