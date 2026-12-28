// SPDX-License-Identifier: AGPL-3.0-only

//! `evidence mark-seen (--artifact <id> | --run <id>)` (#422 LN-7c C;
//! `rd-1026/ln7c/final-query.md` §4; the owner's ruling 70), MCP `ac_evidence_mark_seen`. It reads
//! nothing (`material` reads a material's content; until 0.12.200 this operation was named
//! `evidence read`): a person or an agent confirms that it has seen one evidence frame, or a run
//! (every frame captured in it before the confirmation, and its diagnostic JSON objects written
//! before it). The confirmation is one `client.action`: kind `Command`, control
//! `evidence_read_frame` or `evidence_read_run`, the artifact id or the run id as its path-safe
//! value, surface `cli`; there is no other record and no new record type.
//!
//! The Runtime records it with the connection's origin: (Lab, Lab) from `actinglab`'s command
//! line, (Cli, Cli) from the Lab's MCP server; until Workflow #434 LAB-6S4a the CLI declared the
//! identity card `actingctl` in the same correlation first, since LAB-6S4a (0.12.63) the
//! confirmation is the interaction's only request, the binding's initiator naming where it came
//! from. It refuses a target the ledger does not hold (`client_action_invalid`) and records nothing
//! then. The ledger's frame index links the record to its target (`read_confirmed`), by which the
//! frame cleaner may then remove what it names (`contracts/ledger-store.md`, "Frame cleaner"), a
//! Lab run's diagnostic JSON objects excepted. No confirmation can be taken back.
//! Opening or reading a frame (`ac_run_evidence`, `ac_observe`) is no confirmation.
//! Both sides answer `{target, event_id, sequence, covers}`, `target` being `{artifact_id}` or
//! `{run_id}`; the CLI line's outcome is the completed receipt's code,
//! `request_record_client_action_completed`.
//!
//! #422 LN-7c Q: `covers` is `{evidence_frames, in_kept}`, the evidence frames the confirmation
//! covers (the frame, or the run's frames captured at or before it), counted by the frame
//! cleaner's classification and the kept listing (`actingcommand_ledger::evidence_covers`, its
//! statements on a read-only connection of this process's own to the state root, with the switches
//! of the Runtime's `config.parameters.top_level` and at the Runtime's clock): those in `kept\`
//! (`in_kept`), and those still live and classed Lab or error. A count that cannot be made leaves
//! `covers` out and is the answer's warning; the confirmation is recorded all the same, so it is
//! never sent again for it.

use crate::cli_line;
use crate::codes::ArgumentProblem;
use crate::front::Connection;
use actingcommand_contract::codes::ReceiptCode;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    ArtifactId, CONFIG_TOP_LEVEL_SECTION, ClientActionKind, ClientActionRecord, ClientActionValue,
    EVIDENCE_READ_FRAME_CONTROL, EVIDENCE_READ_RUN_CONTROL, FactScalar, FactValue, RunId,
    RuntimeFactRecord, SanitizationError, config_parameters_fact_key,
};
use actingcommand_ledger::{EvidenceTarget, FrameRetentionSwitches, evidence_covers};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const COMMAND: &str = "evidence";
pub const MARK_SEEN: &str = "mark-seen";
const USAGE: &str =
    "usage: actinglab evidence mark-seen (--artifact <artifact_id> | --run <run_id>)";
/// The `surface_id` of the confirmations the CLI records.
const CLI_SURFACE: &str = "cli";

/// What a confirmation names: one capture frame by its artifact id, or a run.
#[derive(Clone, Copy)]
pub enum Target {
    Frame(ArtifactId),
    Run(RunId),
}

impl Target {
    /// A frame by the canonical text of its artifact id; `None` for any other text.
    pub fn frame(text: &str) -> Option<Self> {
        identifier(text).map(Self::Frame)
    }

    /// A run by the canonical text of its run id; `None` for any other text.
    pub fn run(text: &str) -> Option<Self> {
        identifier(text).map(Self::Run)
    }

    /// The confirmation's control and its value, the target's canonical text.
    fn control(self) -> (&'static str, String) {
        match self {
            Self::Frame(artifact) => (EVIDENCE_READ_FRAME_CONTROL, id_text(&artifact)),
            Self::Run(run) => (EVIDENCE_READ_RUN_CONTROL, id_text(&run)),
        }
    }

    /// The answer's `target`: `{artifact_id}` or `{run_id}`.
    fn answer(self) -> Value {
        match self {
            Self::Frame(artifact) => json!({"artifact_id": artifact}),
            Self::Run(run) => json!({"run_id": run}),
        }
    }

    /// The target as the frame queries name it.
    const fn evidence(self) -> EvidenceTarget {
        match self {
            Self::Frame(artifact) => EvidenceTarget::Frame(artifact),
            Self::Run(run) => EvidenceTarget::Run(run),
        }
    }
}

/// The switches the frame classes read (actingd-config revision 4).
const DEDUP_ERROR_KEY: &str = "frame_retention_dedup_error";
const DEDUP_LAB_KEY: &str = "frame_retention_dedup_lab";

/// Why a confirmation was not recorded.
pub enum Failure {
    /// The Runtime refused the request (its receipt's outcome on top), or did not answer.
    Runtime(RuntimeClientError),
    /// The contract refuses the record.
    Record(SanitizationError),
}

impl Failure {
    /// The failure as one outcome (Workflow #378 A5).
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Runtime(error) => error.outcome(),
            Self::Record(error) => Outcome::new(error.code()),
        }
    }
}

/// Records the confirmation of `target` on `client`, an interaction begun on the caller's
/// connection: one `client.action` of `surface` with the connection's origin. Answers `{target,
/// event_id, sequence, covers}` of the recorded `client.action`, `covers` counted on
/// `state_root`; when it cannot be counted, the answer has no `covers` and the outcome beside it
/// says why (a warning: the confirmation is recorded).
pub fn confirm(
    client: &RuntimeClient,
    surface: &str,
    target: Target,
    state_root: Result<&Path, Outcome>,
) -> Result<(Value, Option<Outcome>), Failure> {
    let (control, value) = target.control();
    let action = ClientActionRecord::new(
        surface,
        control,
        ClientActionKind::Command,
        None,
        Some(ClientActionValue::PathSafeString(value)),
    )
    .map_err(Failure::Record)?;
    let recorded = client
        .record_client_action(action)
        .map_err(Failure::Runtime)?;
    let mut answer = json!({
        "target": target.answer(),
        "event_id": recorded.event_id,
        "sequence": recorded.sequence,
    });
    let warning = match state_root.and_then(|root| covers(client, root, target, recorded.sequence))
    {
        Ok(covers) => {
            answer["covers"] = covers;
            None
        }
        Err(outcome) => Some(outcome),
    };
    Ok((answer, warning))
}

/// #422 LN-7c Q (final-query §4): `{evidence_frames, in_kept}` of the confirmation at `sequence`,
/// with the switches of the Runtime's latest `config.parameters.top_level` at the Runtime's
/// clock (one fact snapshot read, which records nothing). The statements' stop interval and
/// chunk are the defaults of `ledger_observer.read_check_vm_steps` and
/// `ledger_observer.frame_query_chunk_frames`, read from the key table and the defaults file.
fn covers(
    client: &RuntimeClient,
    state_root: &Path,
    target: Target,
    sequence: u64,
) -> Result<Value, Outcome> {
    let observer = actingcommand_runtime_config::EffectiveConfig::default()
        .ledger_observer()
        .map_err(|failure| failure.outcome())?;
    // FACT-PREFIX: the one record read, kept by a Runtime whose manifest declares it.
    let snapshot = crate::runtime_facts::read_as(
        client,
        &[config_parameters_fact_key(CONFIG_TOP_LEVEL_SECTION)],
        &crate::runtime_facts::program_reading(),
    )
    .map_err(|error| error.outcome())?
    .snapshot;
    let covers = evidence_covers(
        state_root,
        target.evidence(),
        sequence,
        switches(&snapshot.records),
        snapshot.taken_at_unix_ms,
        u32::try_from(observer.read_check_vm_steps).unwrap_or(u32::MAX),
        usize::try_from(observer.frame_query_chunk_frames).unwrap_or(usize::MAX),
    )
    .map_err(|error| Outcome::relayed(error.code()))?;
    Ok(json!({
        "evidence_frames": covers.evidence_frames,
        "in_kept": covers.in_kept,
    }))
}

/// The two switches of `config.parameters.top_level` among `records`, each at its default when
/// the fact does not name it.
fn switches(records: &[RuntimeFactRecord]) -> FrameRetentionSwitches {
    let key = config_parameters_fact_key(CONFIG_TOP_LEVEL_SECTION);
    let rows = records
        .iter()
        .find(|record| record.key == key)
        .and_then(|record| match &record.value {
            FactValue::RecordList(rows) => Some(rows.as_slice()),
            _ => None,
        })
        .unwrap_or_default();
    let flag = |name: &str| {
        rows.iter()
            .find_map(|row| match (row.get("key"), row.get("value")) {
                (Some(FactScalar::String(key)), Some(FactScalar::Boolean(value)))
                    if key == name =>
                {
                    Some(*value)
                }
                _ => None,
            })
    };
    let defaults = FrameRetentionSwitches::default();
    FrameRetentionSwitches {
        dedup_error: flag(DEDUP_ERROR_KEY).unwrap_or(defaults.dedup_error),
        dedup_lab: flag(DEDUP_LAB_KEY).unwrap_or(defaults.dedup_lab),
    }
}

/// An identifier from its canonical text; `None` for any other text.
fn identifier<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(Value::String(text.to_owned())).ok()
}

/// An identifier as its canonical text.
fn id_text(id: &impl serde::Serialize) -> String {
    match json!(id) {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

// ---- the CLI

/// The `evidence` command, when it is the first word.
pub fn dispatch(arguments: &[OsString], detail: Detail) -> Option<cli_line::Exit> {
    dispatch_on(arguments, detail, Connection::per_call())
}

/// Workflow #434 LAB-5G1: [`dispatch`] on the caller's `connection`.
pub fn dispatch_on(
    arguments: &[OsString],
    detail: Detail,
    connection: Connection<'_>,
) -> Option<cli_line::Exit> {
    if arguments.first()?.to_str()? != COMMAND {
        return None;
    }
    let (state_root, target) = match parse(arguments) {
        Ok(parsed) => parsed,
        Err(outcome) => return Some(cli_line::failure(&outcome, Some(USAGE))),
    };
    Some(match run(&state_root, target, detail, connection) {
        Ok((answer, warning)) => {
            let mut members = cli_line::members(answer, COMMAND);
            if let Some(warning) = warning {
                members.insert(
                    "warnings".to_owned(),
                    Value::Array(vec![cli_line::warning(&warning)]),
                );
            }
            cli_line::success(
                members,
                &Outcome::new(ReceiptCode::RecordClientActionCompleted),
            )
        }
        // A refused request prints the Runtime's receipt beside its outcome and exits non-zero.
        Err(Failure::Runtime(error)) => match error.received_receipt() {
            Some(receipt) => match serde_json::to_value(receipt) {
                Ok(receipt) => {
                    let mut members = Map::new();
                    members.insert("receipt".to_owned(), receipt);
                    cli_line::receipt(members, &error.outcome(), true)
                }
                Err(_) => cli_line::refused(&error.outcome(), Some(&error.to_string())),
            },
            None => cli_line::refused(&error.outcome(), Some(&error.to_string())),
        },
        Err(failure) => cli_line::refused(&failure.outcome(), None),
    })
}

/// Workflow #434 LAB-5B1 (test builds and, since Workflow #434 LW-1, the feature `test-hooks`, for
/// `core_ops::handed_refusal`): [`parse`]'s refusal of the words [`dispatch_on`] is
/// given, if any.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn parse_refusal(arguments: &[OsString]) -> Option<Outcome> {
    parse(arguments).err()
}

/// `evidence mark-seen` and the flags `flags_of` names for it, each once with a value: exactly
/// one of `--artifact` and `--run`, and `--state-root`. Any other word is `unknown`; an id that is
/// not one is `not_recognised`.
fn parse(arguments: &[OsString]) -> Result<(PathBuf, Target), Outcome> {
    match arguments.get(1).and_then(|word| word.to_str()) {
        Some(MARK_SEEN) => {}
        Some(word) => {
            return Err(cli_line::usage_invalid(
                Some(word),
                ArgumentProblem::NotRecognised,
            ));
        }
        None => return Err(cli_line::usage_invalid(None, ArgumentProblem::Required)),
    }
    let takes = crate::flags_of(COMMAND, Some(MARK_SEEN)).unwrap_or_default();
    let mut values = BTreeMap::<&str, String>::new();
    let mut words = arguments[2..].iter();
    while let Some(word) = words.next() {
        let Some(word) = word.to_str() else {
            return Err(cli_line::usage_invalid(None, ArgumentProblem::NotUtf8));
        };
        let Some(flag) = takes.iter().copied().find(|flag| *flag == word) else {
            return Err(cli_line::usage_invalid(
                Some(word),
                ArgumentProblem::Unknown,
            ));
        };
        if values.contains_key(flag) {
            return Err(cli_line::usage_invalid(
                Some(flag),
                ArgumentProblem::Repeated,
            ));
        }
        let value = words
            .next()
            .ok_or_else(|| cli_line::usage_invalid(Some(flag), ArgumentProblem::ValueMissing))?
            .to_str()
            .ok_or_else(|| cli_line::usage_invalid(Some(flag), ArgumentProblem::NotUtf8))?;
        if value.trim().is_empty() {
            return Err(cli_line::usage_invalid(
                Some(flag),
                ArgumentProblem::ValueMissing,
            ));
        }
        values.insert(flag, value.to_owned());
    }
    let state_root = values
        .remove("--state-root")
        .map(PathBuf::from)
        .ok_or_else(|| cli_line::usage_invalid(Some("--state-root"), ArgumentProblem::Required))?;
    let refused = |flag| cli_line::usage_invalid(Some(flag), ArgumentProblem::NotRecognised);
    let target = match (values.remove("--artifact"), values.remove("--run")) {
        (Some(text), None) => Target::frame(&text).ok_or_else(|| refused("--artifact"))?,
        (None, Some(text)) => Target::run(&text).ok_or_else(|| refused("--run"))?,
        (Some(_), Some(_)) => {
            return Err(cli_line::usage_invalid(
                Some("--run"),
                ArgumentProblem::Conflicting,
            ));
        }
        (None, None) => {
            return Err(cli_line::usage_invalid(
                Some("--artifact"),
                ArgumentProblem::Required,
            ));
        }
    };
    Ok((state_root, target))
}

/// Connects as `connection` says, begins an interaction and records the confirmation, its `covers`
/// counted on `state_root`. Workflow #434 LAB-6S4a (0.12.63): the identity card
/// `actingctl` it declared in the interaction first is gone; the initiator its connection's
/// binding carries names where it came from.
fn run(
    state_root: &Path,
    target: Target,
    detail: Detail,
    connection: Connection<'_>,
) -> Result<(Value, Option<Outcome>), Failure> {
    let client = connection
        .reach(state_root, |config| match detail {
            Detail::Codes => config.with_detail(Detail::Codes),
            Detail::Full => config,
        })
        .and_then(|connection| connection.begin_interaction())
        .map_err(Failure::Runtime)?;
    confirm(&client, CLI_SURFACE, target, Ok(state_root))
}
