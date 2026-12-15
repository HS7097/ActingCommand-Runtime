// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl facts --program | --instance <selector>` and `actingctl status --config`
//! (Workflow #389 MCP-4; MCP-0 command table v1.1 §4.4), the CLI originals of MCP `ac_facts` with
//! `scope` program, instance and config. Both sides build one `FactsRequest`, read it with
//! `read` and answer the same object, `{scope, read_at_unix_ms, snapshot | records,
//! records_total, records_kept}`: the CLI prints it as its line beside the outcome, MCP as its
//! result, exported whole past the output budget (§2.2; Workflow #434 LAB-5D: [`within_budget`],
//! with the budget MCP passes). No read records anything in the
//! ledger: `RuntimeFactSnapshot` for program and config, `InstanceFactSnapshot` for one instance,
//! whose selector one status read resolves (§2.5), read in pages since Workflow #503 FACT-P when
//! the read without pages is refused past one frame, and answered whole as before. Fix round 1:
//! the read answers its warnings beside the answer ([`Answered`]), and each face gives them
//! beside its line or result, exported or not ([`fitted_warnings`]).

use crate::budget::{self, Budget, Fitted};
use crate::codes::ActingctlCode;
use crate::instance_selector::{self, SelectorMiss};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CONFIG_PARAMETERS_FACT_PREFIX, CONFIG_SELECTION_FACT_KEY, CONFIG_SUBSYSTEMS_FACT_KEY,
    RuntimeFactSnapshot,
};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde::Serialize;
use serde_json::{Map, Value, json};

/// FACT-PREFIX: the records `status --config` answers ([`config_records`]), as the prefixes of
/// one read.
const CONFIG_FACT_PREFIXES: [&str; 3] = [
    CONFIG_SUBSYSTEMS_FACT_KEY,
    CONFIG_SELECTION_FACT_KEY,
    CONFIG_PARAMETERS_FACT_PREFIX,
];

/// The members an answer written whole to its caller's export keeps beside `export` (Workflow
/// #429 R-4: the config read's `config_version` too). Workflow #434 LAB-5D: moved from MCP's
/// `ac_facts`.
const EXPORTED_HEADER: [&str; 5] = [
    "scope",
    "read_at_unix_ms",
    "records_total",
    "records_kept",
    "config_version",
];

/// Workflow #434 LAB-5D: the answer of `facts` and `config`, `answer`, within `budget`, the one
/// way of the reads that export ([`budget::exported`]): whole without a budget, when it fits or
/// for a caller with no export; otherwise written whole through the caller's export and answered
/// as `{scope, read_at_unix_ms, records_total, records_kept, config_version?, export}` with the
/// warning `answer_exported`.
pub fn within_budget(answer: Value, budget: Option<&Budget<'_>>) -> Result<Fitted, Outcome> {
    budget::exported(answer, &EXPORTED_HEADER, budget)
}

/// What [`read`] answered (Workflow #503 FACT-P fix round 1, ruling 4): the answer, and the
/// read's warnings: `instance_facts_view_changed` when the facts of an instance were read in pages
/// and the view changed while they were read, so that a merge of more than one instant is never
/// silent; none otherwise.
#[derive(Debug)]
pub struct Answered {
    pub answer: Value,
    pub warnings: Vec<Outcome>,
}

/// Workflow #503 FACT-P fix round 1: the warnings a face gives beside `fitted`, an answer of
/// [`read`] within its budget: `answer_exported` first when the answer was written whole to the
/// caller's export, then `read`, the read's own, so that the read's warning is given whether or
/// not the answer was exported. The `Fitted` returned keeps no note of its own.
pub fn fitted_warnings(mut fitted: Fitted, read: Vec<Outcome>) -> (Fitted, Vec<Outcome>) {
    let warnings = fitted.exported.take().into_iter().chain(read).collect();
    (fitted, warnings)
}

/// What one read answers: the CLI form, the MCP `scope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// `facts --program`: the Runtime's own fact store.
    Program,
    /// `status --config`: only the store's `config.*` records.
    Config,
    /// `facts --instance <selector>`: one instance's facts.
    Instance,
}

impl Scope {
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Program, Self::Config, Self::Instance]
            .into_iter()
            .find(|scope| scope.as_str() == text)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Config => "config",
            Self::Instance => "instance",
        }
    }
}

/// One read, as either side parsed it.
pub enum FactsRequest {
    Program {
        key_prefix: Option<String>,
    },
    Config,
    /// `selector`: the instance's alias, instance_id or ADB port.
    Instance {
        selector: String,
        key_prefix: Option<String>,
    },
}

impl FactsRequest {
    const fn scope(&self) -> Scope {
        match self {
            Self::Program { .. } => Scope::Program,
            Self::Config => Scope::Config,
            Self::Instance { .. } => Scope::Instance,
        }
    }
}

/// Why a read answered nothing.
#[derive(Debug)]
pub enum Failure {
    /// The selector names no instance of the Runtime's status, or more than one.
    Selector {
        miss: SelectorMiss,
        selector: String,
    },
    /// `status --config`: the snapshot carries no `config.subsystems` or no
    /// `config.parameters.<section>` record (`config_facts_missing`).
    ConfigFactsMissing,
    Runtime(RuntimeClientError),
    /// The answer does not encode as JSON.
    Output(serde_json::Error),
}

/// The answer to `request`: `{scope, read_at_unix_ms, snapshot | records, records_total,
/// records_kept}`. `read_at_unix_ms` is the Runtime's clock at the read (the snapshot's
/// `taken_at_unix_ms`, the instance read's sampled interval end), against which each record's
/// `observed_at_unix_ms` and `expires_at_unix_ms` tell its freshness. `records_total` counts
/// the records the read returned, `records_kept` those the answer holds. Workflow #429 R-4
/// (register §1.239): the config read also answers `config_version`, the settings' version the
/// Runtime read with its records, when it answers one (the next `expected_version`). Workflow
/// #503 FACT-P fix round 1: beside it, the read's warnings ([`Answered`]).
pub fn read(client: &RuntimeClient, request: &FactsRequest) -> Result<Answered, Failure> {
    let kept =
        |prefix: Option<&str>, key: &str| prefix.is_none_or(|prefix| key.starts_with(prefix));
    // Workflow #429 R-4: the settings' version the config read answers beside its records.
    let mut config_version = None;
    let mut warnings = Vec::new();
    let (read_at_unix_ms, member, body, records_total, records_kept) = match request {
        // FACT-PREFIX (`runtime-client` 27): with `--key-prefix`, the Runtime keeps the prefix's
        // records before it builds and measures its answer when its manifest declares it, and
        // answers the store's records before them; without one, the whole store, which is refused
        // past one frame as before (paged whole reads are a later slice).
        FactsRequest::Program {
            key_prefix: Some(prefix),
        } => {
            let read = crate::runtime_facts::read(
                client,
                &[prefix],
                crate::runtime_facts::program_root().as_deref(),
            )
            .map_err(Failure::Runtime)?;
            let answered = read.snapshot.records.len();
            (
                read.snapshot.taken_at_unix_ms,
                "snapshot",
                encode(&read.snapshot)?,
                usize::try_from(read.records_total).unwrap_or(usize::MAX),
                answered,
            )
        }
        FactsRequest::Program { key_prefix: None } => {
            let snapshot = client.runtime_fact_snapshot().map_err(Failure::Runtime)?;
            let total = snapshot.records.len();
            (
                snapshot.taken_at_unix_ms,
                "snapshot",
                encode(&snapshot)?,
                total,
                total,
            )
        }
        // FACT-PREFIX: the records `config_records` reads alone, kept by a Runtime whose manifest
        // declares it; `records_total` the store's records, as before.
        FactsRequest::Config => {
            let read = crate::runtime_facts::read(
                client,
                &CONFIG_FACT_PREFIXES,
                crate::runtime_facts::program_root().as_deref(),
            )
            .map_err(Failure::Runtime)?;
            config_version = read.config_version;
            let records = config_records(&read.snapshot)?;
            (
                read.snapshot.taken_at_unix_ms,
                "records",
                encode(&records)?,
                usize::try_from(read.records_total).unwrap_or(usize::MAX),
                records.len(),
            )
        }
        FactsRequest::Instance {
            selector,
            key_prefix,
        } => {
            let status = client.status().map_err(Failure::Runtime)?;
            let alias = instance_selector::select(status.instances(), selector)
                .map_err(|miss| Failure::Selector {
                    miss,
                    selector: selector.clone(),
                })?
                .instance_alias()
                .to_owned();
            // Workflow #428 S168-LB1a (`runtime-client` 7): the Runtime keeps the prefix's records
            // before it builds and measures the view, and answers the instance's records before
            // the filter as `records_total`. Workflow #503 FACT-P (`runtime-client` 16; fix round
            // 1): read whole in one frame when it fits, else in pages, every page, so that an
            // instance larger than one frame is answered whole, the read's time the last page's,
            // and a view that changed while its pages were read says so.
            let whole = client
                .instance_fact_snapshot_whole(&alias, key_prefix.as_deref())
                .map_err(Failure::Runtime)?;
            if whole.view_changed {
                warnings.push(Outcome::new(ActingctlCode::InstanceFactsViewChanged));
            }
            let read = whole.read;
            let mut snapshot = read.snapshot;
            let total = read.records_total.map_or(snapshot.records.len(), |total| {
                usize::try_from(total).unwrap_or(usize::MAX)
            });
            snapshot
                .records
                .retain(|record| kept(key_prefix.as_deref(), &record.key));
            let answered = snapshot.records.len();
            (
                read.source.sampled_completed_at_unix_ms,
                "snapshot",
                encode(&snapshot)?,
                total,
                answered,
            )
        }
    };
    let mut answer = Map::new();
    answer.insert("scope".to_owned(), json!(request.scope().as_str()));
    answer.insert("read_at_unix_ms".to_owned(), json!(read_at_unix_ms));
    answer.insert(member.to_owned(), body);
    answer.insert("records_total".to_owned(), json!(records_total));
    answer.insert("records_kept".to_owned(), json!(records_kept));
    if let Some(version) = config_version {
        answer.insert("config_version".to_owned(), json!(version));
    }
    Ok(Answered {
        answer: Value::Object(answer),
        warnings,
    })
}

/// `status --config` (Workflow #387 D1b): `config.subsystems`, `config.selection` when recorded,
/// and every `config.parameters.<section>` in key order; a snapshot without `config.subsystems`
/// or without any section is `config_facts_missing`, never an empty list.
fn config_records(
    snapshot: &RuntimeFactSnapshot,
) -> Result<Vec<&actingcommand_contract::RuntimeFactRecord>, Failure> {
    let record = |key: &str| snapshot.records.iter().find(|record| record.key == key);
    let mut sections = snapshot
        .records
        .iter()
        .filter(|record| record.key.starts_with(CONFIG_PARAMETERS_FACT_PREFIX))
        .collect::<Vec<_>>();
    if sections.is_empty() {
        return Err(Failure::ConfigFactsMissing);
    }
    sections.sort_by(|left, right| left.key.cmp(&right.key));
    let mut records = vec![record(CONFIG_SUBSYSTEMS_FACT_KEY).ok_or(Failure::ConfigFactsMissing)?];
    records.extend(record(CONFIG_SELECTION_FACT_KEY));
    records.extend(sections);
    Ok(records)
}

fn encode(value: &impl Serialize) -> Result<Value, Failure> {
    serde_json::to_value(value).map_err(Failure::Output)
}
