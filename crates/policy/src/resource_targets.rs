// SPDX-License-Identifier: AGPL-3.0-only

//! Instance resource target policies (Workflow #308 RT-S1a/S1b, #335 S2b): the
//! `actingcommand.resource-targets.v1` and `.v2` documents, their formal parse and their check
//! against the active catalog and an authoritative projection, the record-list rows the Runtime
//! stores as the instance fact `session.resource_targets`, the pure target helpers the entry and
//! the evaluator share, and the evaluator's reading and scoring of stored policies: a v1 policy
//! scores its named tasks as before, a v2 policy weighs every produced resource of the instance
//! with its declared valuation plus its target's shortfall. Since SS-1 (Alice's ruling 100) the
//! declared valuation weighs every producing task on every instance, with or without a policy.
//! Workflow #455 G-R2a adds the `.v3` document, the goal document's value store (module `v3`), whose
//! targets the evaluator reads as a v2 policy's. Nothing here reads a clock, a file or the
//! network.

mod v3;

pub(crate) use v3::declares_v3;
use v3::{CheckedDocument, LapsedTarget};
pub use v3::{
    ComposedResourceTargets, MAX_RESOURCE_TARGET_ENTRIES, MAX_RESOURCE_TARGET_ENTRY_VALUE_BYTES,
    RESOURCE_TARGETS_SCHEMA_VERSION_V3, ResourceTargetEntry, ResourceTargetSpecV3,
    ResourceTargetsDocumentV3, TargetSetter,
};
// Workflow #463 V2: the entry rows a run's variables read. Fix round 2: public, what a view of an
// application's values reads as a dispatch does; and the one table of the channels a row names.
pub(crate) use v3::set_channel;
pub use v3::{StoredEntry, stored_v3_entries};
// Workflow #463 V3: the goal page's reading of a stored record and the one-row edit.
pub use v3::{
    EditedGoalRecord, GoalRecordEdit, GoalRecordRefusal, StoredGoalEntry, StoredGoalRecord,
    StoredGoalTarget, edit_goal_record, goal_entry_value_fits, pool_capacity, stored_goal_record,
};

use std::collections::{BTreeMap, BTreeSet};

use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome, Record};
use actingcommand_contract::{
    FactScalar as ContractFactScalar, MAX_DESIGNATED_EFFECT_REPEATS, MAX_RESOURCE_TARGETS,
    MAX_RESOURCE_TARGETS_DOCUMENT_BYTES, NotTargetableResource, PoolCapacitySource,
    PoolReadingPending, PoolReadingSource, PoolViewCapacity, PoolViewRegeneration, PoolViewRow,
    RESOURCE_TARGETS_FACT_KEY, ResourceTargetCondition, ResourceTargetConditionState,
    ResourceTargetObservation, ResourceTargetPendingReason, ResourceTargetsRejection,
    ResourceTargetsRejectionReason, RuntimeErrorCode, TargetableResource,
};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use crate::canonical::canonical_serialized;
use crate::codes::PolicyCode;
use crate::evaluator::{
    Amounts, ConsumptionAmounts, LiftingReads, activity_scope_specificity, pool_bound,
    project_given_validity, project_pool_value, project_time_validity, scope_matches_instance,
    with_amount_source, with_gain_unread, with_values,
};
use crate::record_needs::{
    GoalNeedTaken, HELD_BY_BOOK, InstanceRecordNeeds, NeedNumbers, NeedPending, PoolNeed,
    PoolNeedKind, RecordNeeds, need_reason, not_stacked_reason,
};
use crate::source::{CatalogDocumentSource, SourceMap, parse_document};
use crate::{
    CatalogDiagnostic, CatalogDiagnosticCode, CompiledCatalog, ConsumptionFact, DecisionReason,
    EvaluationFacts, EvaluationTime, FactScalar, FactValue, GivenBookState, GivenBooks,
    GivenPoolReadings, GivenReadingState, InstanceSnapshot, MAX_ID_BYTES, ObservationRef,
    ObservedFact, PolicyEvaluationError, PolicyEvaluationResult, PoolCapacity, PoolProjection,
    PoolSpec, PoolValueSnapshot, PoolValueSource, ResourceEffectSpec, SchedulingDocumentKind,
    ScopeSelector, TaskRuntimeSnapshot, TaskSpec,
};
use actingcommand_selection_policy::UnknownReason;

pub const RESOURCE_TARGETS_SCHEMA_VERSION: &str = "actingcommand.resource-targets.v1";
/// The valuation-aware document (Workflow #335 S2b).
pub const RESOURCE_TARGETS_SCHEMA_VERSION_V2: &str = "actingcommand.resource-targets.v2";
/// Most tasks one target names.
pub const MAX_TASKS_PER_RESOURCE_TARGET: usize = 32;
/// Most task references one policy document holds.
pub const MAX_RESOURCE_TARGET_TASKS: usize = 128;
/// Upper bound of `importance_milli`, of a target weight and of a task target score.
pub const MAX_RESOURCE_TARGET_MILLI: u64 = 1_000_000;
/// Upper bound of `condition.amount` and `scale`: the canonical safe integer. #455 B3-P (register
/// §1.522): also of a pool's `target_defaults.scale`, which the catalog compiler checks.
pub(crate) const MAX_RESOURCE_TARGET_AMOUNT: u64 = 9_007_199_254_740_991;
/// Longest policy lifetime: the fact TTL ceiling (one year).
const MAX_RESOURCE_TARGETS_VALIDITY_MS: u64 = actingcommand_contract::MAX_FACT_TTL_MS;
const MAX_REJECTION_FIELD_PATH_BYTES: usize = 4096;
const DOCUMENT_SOURCE_URI: &str = "memory://resource-targets.json";

/// The `actingcommand.resource-targets.v1` document of one instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceTargetsDocument {
    pub schema_version: String,
    pub instance: String,
    /// Required when `targets` is non-empty; must be absent when it is empty (a withdrawal).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_u64"
    )]
    pub valid_until_unix_ms: Option<u64>,
    pub targets: Vec<ResourceTargetSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceTargetSpec {
    pub id: String,
    /// A pool as the game root's files write its id (#503 GOAL-1: `target_pool` gives its
    /// catalog pool for the instance).
    pub resource: String,
    pub condition: TargetCondition,
    /// The gap at which the target weight equals `importance_milli`.
    pub scale: u64,
    pub importance_milli: u64,
    pub rule: TargetRule,
    pub apply: TargetApplication,
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TargetCondition {
    AtLeast { amount: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetRule {
    ShortfallLinear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetApplication {
    pub mode: TargetMode,
    pub weight: TargetWeight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetMode {
    Adjust,
    Override,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetWeight {
    ScoreStage,
}

fn present_u64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    u64::deserialize(deserializer).map(Some)
}

/// The `actingcommand.resource-targets.v2` document of one instance (Workflow #335 S2b). It
/// keeps the v1 fields; a target's `scale`, `importance_milli`, `rule` and `tasks` may be left
/// out and are then resolved from the pool's `valuation` in every evaluation, and an override
/// may state whether it keeps the manual offset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceTargetsDocumentV2 {
    pub schema_version: String,
    pub instance: String,
    /// Required when `targets` is non-empty; must be absent when it is empty (a withdrawal).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub valid_until_unix_ms: Option<u64>,
    pub targets: Vec<ResourceTargetSpecV2>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceTargetSpecV2 {
    pub id: String,
    /// A pool as the game root's files write its id (#503 GOAL-1), named by at most one target of
    /// the document.
    pub resource: String,
    pub condition: TargetCondition,
    /// The gap step `S`; absent takes the pool's `valuation.scale`, else (#455 B3-P) its
    /// `target_defaults.scale`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub scale: Option<u64>,
    /// `I`, extra milli per produced step for each missing step `S`; absent takes the pool's
    /// `valuation.gap.weight_milli`, else (#455 B3-P) its `target_defaults.importance_milli`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub importance_milli: Option<u64>,
    /// Absent takes the pool's `valuation.gap.rule`, or `shortfall_linear` without a gap block.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub rule: Option<TargetRule>,
    pub apply: TargetApplicationV2,
    /// Required in `override` mode; absent covers every candidate of the instance that
    /// produces the resource.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub tasks: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetApplicationV2 {
    pub mode: TargetMode,
    pub weight: TargetWeight,
    /// Only in `override` mode; absent is `keep`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub manual_offset: Option<ManualOffset>,
}

/// Whether an effective v2 override keeps the candidate's manual offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManualOffset {
    Keep,
    Supersede,
}

/// An optional field that, when present, holds a value: an explicit `null` is a type mismatch.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// A structurally valid document with its source positions.
#[derive(Debug)]
pub struct ParsedResourceTargets {
    /// The v1 document; for a v2 document only its header (`schema_version`, `instance`,
    /// `valid_until_unix_ms`) without targets.
    document: ResourceTargetsDocument,
    /// The v2 document; `None` for a v1 one.
    document_v2: Option<ResourceTargetsDocumentV2>,
    /// Workflow #455 G-R2a: the v3 document; `None` for a v1 or v2 one. Its header shows in
    /// `document` without a lifetime: a v3 document has none of its own.
    document_v3: Option<ResourceTargetsDocumentV3>,
    source_map: SourceMap,
}

impl ParsedResourceTargets {
    /// The v1 document as parsed. A v2 document shows here only its header, without targets:
    /// read either version through [`Self::instance`] and [`Self::valid_until_unix_ms`].
    pub fn document(&self) -> &ResourceTargetsDocument {
        &self.document
    }

    /// The instance the document names, for either version.
    pub fn instance(&self) -> &str {
        &self.document.instance
    }

    /// The policy lifetime, for either version; `None` exactly for a withdrawal.
    pub fn valid_until_unix_ms(&self) -> Option<u64> {
        self.document.valid_until_unix_ms
    }
}

/// A document checked against the active catalog and an authoritative projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedResourceTargets {
    /// `sha256:<hex>` of the canonical serialization of the document.
    pub policy_sha256: String,
    /// The stored record-list rows: one `policy` header, one `target` row per target and one
    /// `task` row per task reference, in document order.
    pub rows: Vec<BTreeMap<String, ContractFactScalar>>,
    /// What each target observes in the projection, in document order.
    pub conditions: Vec<ResourceTargetCondition>,
    /// Workflow #455 G-R2a: the instance the document names, its lifetime (none for a v3
    /// document) and the document, which [`Self::compose`] writes over the stored record. For a
    /// v3 document `rows` is empty and `policy_sha256` names it as composed over no record.
    instance: String,
    valid_until_unix_ms: Option<u64>,
    document: CheckedDocument,
}

/// Why a document cannot be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceTargetsError {
    /// The document is refused at one field; nothing is recorded.
    Rejected(Box<ResourceTargetsRejection>),
    /// The time-validity projection shared with the evaluator failed.
    Evaluation(PolicyEvaluationError),
    /// A result the parser or the canonical encoder cannot produce for a valid input.
    Internal(Code),
}

/// Parses the raw document with the scheduling declaration parser and checks everything that
/// needs neither the catalog nor the projection: size, JSON and field types, schema version,
/// bounds and identifier charset, uniqueness, and whether `valid_until_unix_ms` belongs.
/// A document whose top-level `schema_version` is exactly the v2 string takes the v2 checks
/// (Workflow #335 S2b); every other document takes the v1 path unchanged. Takes no lock and
/// reads nothing but `bytes`.
pub fn parse_resource_targets(bytes: &[u8]) -> Result<ParsedResourceTargets, ResourceTargetsError> {
    use ResourceTargetsRejectionReason as Reason;
    if bytes.len() > MAX_RESOURCE_TARGETS_DOCUMENT_BYTES {
        return Err(rejected(String::new(), 1, 1, Reason::OutOfRange));
    }
    let source = CatalogDocumentSource::new(DOCUMENT_SOURCE_URI, bytes.to_vec());
    // Workflow #455 G-R2a: exactly the v3 string takes the v3 checks.
    if declares_v3(bytes) {
        return v3::parse_resource_targets_v3(&source);
    }
    if declares_v2(bytes) {
        return parse_resource_targets_v2(&source);
    }
    let parsed =
        parse_document::<ResourceTargetsDocument>(&source, SchedulingDocumentKind::ResourceTargets)
            .map_err(|diagnostic| declaration_rejection(*diagnostic))?;
    let parsed = ParsedResourceTargets {
        document: parsed.value,
        document_v2: None,
        document_v3: None,
        source_map: parsed.source_map,
    };
    let document = &parsed.document;
    let at = |path: String, reason| rejected_at(&parsed.source_map, path, reason);
    if document.schema_version != RESOURCE_TARGETS_SCHEMA_VERSION {
        return Err(at(
            "/schema_version".to_owned(),
            Reason::UnsupportedSchemaVersion,
        ));
    }
    if document.targets.len() > MAX_RESOURCE_TARGETS {
        return Err(at("/targets".to_owned(), Reason::OutOfRange));
    }
    let mut task_references = 0_usize;
    for (index, target) in document.targets.iter().enumerate() {
        let path = format!("/targets/{index}");
        if !valid_identifier(&target.id) {
            return Err(at(format!("{path}/id"), Reason::InvalidValue));
        }
        let TargetCondition::AtLeast { amount } = target.condition;
        if !(1..=MAX_RESOURCE_TARGET_AMOUNT).contains(&amount) {
            return Err(at(format!("{path}/condition/amount"), Reason::OutOfRange));
        }
        if !(1..=MAX_RESOURCE_TARGET_AMOUNT).contains(&target.scale) {
            return Err(at(format!("{path}/scale"), Reason::OutOfRange));
        }
        if !(1..=MAX_RESOURCE_TARGET_MILLI).contains(&target.importance_milli) {
            return Err(at(format!("{path}/importance_milli"), Reason::OutOfRange));
        }
        if !(1..=MAX_TASKS_PER_RESOURCE_TARGET).contains(&target.tasks.len()) {
            return Err(at(format!("{path}/tasks"), Reason::OutOfRange));
        }
        for task_index in 0..target.tasks.len() {
            task_references += 1;
            if task_references > MAX_RESOURCE_TARGET_TASKS {
                return Err(at(format!("{path}/tasks/{task_index}"), Reason::OutOfRange));
            }
        }
    }
    let mut target_ids = BTreeSet::new();
    let mut task_ids = BTreeSet::new();
    for (index, target) in document.targets.iter().enumerate() {
        if !target_ids.insert(target.id.as_str()) {
            return Err(at(format!("/targets/{index}/id"), Reason::DuplicateId));
        }
        for (task_index, task) in target.tasks.iter().enumerate() {
            if !task_ids.insert(task.as_str()) {
                return Err(at(
                    format!("/targets/{index}/tasks/{task_index}"),
                    Reason::DuplicateTask,
                ));
            }
        }
    }
    match (document.targets.is_empty(), document.valid_until_unix_ms) {
        (false, None) => {
            return Err(at("/valid_until_unix_ms".to_owned(), Reason::MissingField));
        }
        (true, Some(_)) => {
            return Err(at("/valid_until_unix_ms".to_owned(), Reason::InvalidValue));
        }
        _ => {}
    }
    Ok(parsed)
}

/// The version probe (Workflow #335 S2b): whether the document's top-level `schema_version` is
/// exactly the v2 string. It refuses nothing; a document it cannot read takes the v1 path,
/// whose parse reports it, so every non-v2 document meets the v1 rejections unchanged.
pub(crate) fn declares_v2(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes).is_ok_and(|document| {
        document
            .get("schema_version")
            .and_then(serde_json::Value::as_str)
            == Some(RESOURCE_TARGETS_SCHEMA_VERSION_V2)
    })
}

/// A declaration parser refusal as a document rejection.
fn declaration_rejection(diagnostic: CatalogDiagnostic) -> ResourceTargetsError {
    use ResourceTargetsRejectionReason as Reason;
    let reason = match diagnostic.code {
        CatalogDiagnosticCode::InvalidJson => Reason::InvalidJson,
        CatalogDiagnosticCode::DuplicateKey => Reason::DuplicateKey,
        CatalogDiagnosticCode::UnknownField => Reason::UnknownField,
        CatalogDiagnosticCode::MissingRequiredField => Reason::MissingField,
        CatalogDiagnosticCode::TypeMismatch => Reason::InvalidType,
        _ => {
            return ResourceTargetsError::Internal(
                PolicyCode::ResourceTargetsParserCodeUnexpected.code(),
            );
        }
    };
    rejected(
        diagnostic.json_path,
        diagnostic.source.line,
        diagnostic.source.column,
        reason,
    )
}

/// The v2 half of [`parse_resource_targets`], on the source it built: the declaration parse,
/// then bounds and identifier charset, uniqueness (target ids, tasks, resources), the apply
/// rules and whether `valid_until_unix_ms` belongs.
fn parse_resource_targets_v2(
    source: &CatalogDocumentSource,
) -> Result<ParsedResourceTargets, ResourceTargetsError> {
    use ResourceTargetsRejectionReason as Reason;
    let parsed = parse_document::<ResourceTargetsDocumentV2>(
        source,
        SchedulingDocumentKind::ResourceTargets,
    )
    .map_err(|diagnostic| declaration_rejection(*diagnostic))?;
    let (document, source_map) = (parsed.value, parsed.source_map);
    let at = |path: String, reason| rejected_at(&source_map, path, reason);
    if document.schema_version != RESOURCE_TARGETS_SCHEMA_VERSION_V2 {
        return Err(at(
            "/schema_version".to_owned(),
            Reason::UnsupportedSchemaVersion,
        ));
    }
    if document.targets.len() > MAX_RESOURCE_TARGETS {
        return Err(at("/targets".to_owned(), Reason::OutOfRange));
    }
    let mut task_references = 0_usize;
    for (index, target) in document.targets.iter().enumerate() {
        let path = format!("/targets/{index}");
        if !valid_identifier(&target.id) {
            return Err(at(format!("{path}/id"), Reason::InvalidValue));
        }
        let TargetCondition::AtLeast { amount } = target.condition;
        if !(1..=MAX_RESOURCE_TARGET_AMOUNT).contains(&amount) {
            return Err(at(format!("{path}/condition/amount"), Reason::OutOfRange));
        }
        if target
            .scale
            .is_some_and(|scale| !(1..=MAX_RESOURCE_TARGET_AMOUNT).contains(&scale))
        {
            return Err(at(format!("{path}/scale"), Reason::OutOfRange));
        }
        if target
            .importance_milli
            .is_some_and(|importance| !(1..=MAX_RESOURCE_TARGET_MILLI).contains(&importance))
        {
            return Err(at(format!("{path}/importance_milli"), Reason::OutOfRange));
        }
        if let Some(tasks) = &target.tasks {
            if !(1..=MAX_TASKS_PER_RESOURCE_TARGET).contains(&tasks.len()) {
                return Err(at(format!("{path}/tasks"), Reason::OutOfRange));
            }
            for task_index in 0..tasks.len() {
                task_references += 1;
                if task_references > MAX_RESOURCE_TARGET_TASKS {
                    return Err(at(format!("{path}/tasks/{task_index}"), Reason::OutOfRange));
                }
            }
        }
    }
    let mut target_ids = BTreeSet::new();
    let mut task_ids = BTreeSet::new();
    let mut resources = BTreeSet::new();
    for (index, target) in document.targets.iter().enumerate() {
        if !target_ids.insert(target.id.as_str()) {
            return Err(at(format!("/targets/{index}/id"), Reason::DuplicateId));
        }
        for (task_index, task) in target.tasks.iter().flatten().enumerate() {
            if !task_ids.insert(task.as_str()) {
                return Err(at(
                    format!("/targets/{index}/tasks/{task_index}"),
                    Reason::DuplicateTask,
                ));
            }
        }
        if !resources.insert(target.resource.as_str()) {
            return Err(at(
                format!("/targets/{index}/resource"),
                Reason::DuplicateId,
            ));
        }
    }
    for (index, target) in document.targets.iter().enumerate() {
        match (target.apply.mode, target.apply.manual_offset, &target.tasks) {
            (TargetMode::Adjust, Some(_), _) => {
                return Err(at(
                    format!("/targets/{index}/apply/manual_offset"),
                    Reason::InvalidValue,
                ));
            }
            (TargetMode::Override, _, None) => {
                return Err(at(format!("/targets/{index}/tasks"), Reason::MissingField));
            }
            _ => {}
        }
    }
    match (document.targets.is_empty(), document.valid_until_unix_ms) {
        (false, None) => {
            return Err(at("/valid_until_unix_ms".to_owned(), Reason::MissingField));
        }
        (true, Some(_)) => {
            return Err(at("/valid_until_unix_ms".to_owned(), Reason::InvalidValue));
        }
        _ => {}
    }
    Ok(ParsedResourceTargets {
        document: ResourceTargetsDocument {
            schema_version: document.schema_version.clone(),
            instance: document.instance.clone(),
            valid_until_unix_ms: document.valid_until_unix_ms,
            targets: Vec::new(),
        },
        document_v2: Some(document),
        document_v3: None,
        source_map,
    })
}

/// Checks a parsed document against the active catalog and an authoritative projection
/// (`facts`) at `time`: the instance, the policy lifetime, then per target its resource and
/// its tasks. On success returns the policy identity, the rows to store and the current
/// condition of every target. Pure: reads nothing but its arguments.
pub fn check_resource_targets(
    parsed: &ParsedResourceTargets,
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> Result<CheckedResourceTargets, ResourceTargetsError> {
    check_resource_targets_with_readings(
        parsed,
        catalog,
        facts,
        &GivenPoolReadings::default(),
        time,
    )
}

/// #455 P2 (register §1.505, ruling 7): [`check_resource_targets`] with the readings the host gave
/// the pools read from rows of a list (`readings`), taken under the same locks as `facts`: a
/// target on such a pool is checked as one on a fact pool, and its condition is computed from the
/// reading ([`observe_target`]).
pub fn check_resource_targets_with_readings(
    parsed: &ParsedResourceTargets,
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    readings: &GivenPoolReadings,
    time: EvaluationTime,
) -> Result<CheckedResourceTargets, ResourceTargetsError> {
    use ResourceTargetsRejectionReason as Reason;
    let given = project_given_validity(catalog, readings, &facts.instances, time)
        .map_err(ResourceTargetsError::Evaluation)?;
    if let Some(document) = &parsed.document_v3 {
        return v3::check_resource_targets_v3(parsed, document, catalog, facts, &given, time);
    }
    if let Some(document) = &parsed.document_v2 {
        return check_resource_targets_v2(parsed, document, catalog, facts, &given, time);
    }
    let document = &parsed.document;
    let at = |path: String, reason| rejected_at(&parsed.source_map, path, reason);
    let instance = facts
        .instances
        .iter()
        .find(|instance| instance.instance_id == document.instance)
        .ok_or_else(|| at("/instance".to_owned(), Reason::UnknownInstance))?;
    if let Some(valid_until) = document.valid_until_unix_ms
        && (valid_until <= time.unix_ms
            || valid_until
                > time
                    .unix_ms
                    .saturating_add(MAX_RESOURCE_TARGETS_VALIDITY_MS))
    {
        return Err(at(
            "/valid_until_unix_ms".to_owned(),
            Reason::ValidityOutOfRange,
        ));
    }
    let mut resolved = Vec::with_capacity(document.targets.len());
    for (index, target) in document.targets.iter().enumerate() {
        resolved.push(
            resolve_target(catalog, target, instance)
                .map_err(|(reason, path)| at(format!("/targets/{index}{path}"), reason))?,
        );
    }
    let canonical = canonical_serialized(document).map_err(|_| {
        ResourceTargetsError::Internal(PolicyCode::ResourceTargetsCanonicalEncodeFailed.code())
    })?;
    let policy_sha256 = format!("sha256:{:x}", Sha256::digest(canonical));
    let projected =
        project_time_validity(catalog, facts, time).map_err(ResourceTargetsError::Evaluation)?;
    let conditions = document
        .targets
        .iter()
        .zip(&resolved)
        .map(|(target, resolved)| {
            let TargetCondition::AtLeast { amount } = target.condition;
            ResourceTargetCondition {
                target_id: target.id.clone(),
                // #503 GOAL-1 (fix round 1, the coordinator's ruling): an answer about a target
                // names its pool as the target does, the file's id, never a composed copy's id.
                resource: target.resource.clone(),
                fact_key: resolved.fact_key.clone(),
                state: match observe_target(
                    &projected,
                    &given,
                    instance,
                    resolved.pool,
                    &resolved.fact_key,
                    time,
                ) {
                    TargetObservation::Known {
                        current,
                        observed_at_unix_ms,
                        ..
                    } => ResourceTargetConditionState::Computed {
                        current,
                        observed_at_unix_ms,
                        gap: amount.saturating_sub(current.unsigned_abs()),
                    },
                    TargetObservation::Pending { reason } => {
                        ResourceTargetConditionState::AwaitingObservation { reason }
                    }
                },
            }
        })
        .collect();
    // Workflow #455 G-R2a: over a v3 record a v1 document is refused at its version.
    let ResourceTargetsError::Rejected(over_v3) = at(
        "/schema_version".to_owned(),
        Reason::UnsupportedSchemaVersion,
    ) else {
        return Err(ResourceTargetsError::Internal(
            PolicyCode::ResourceTargetsParserCodeUnexpected.code(),
        ));
    };
    Ok(CheckedResourceTargets {
        rows: encode_rows(document, &policy_sha256),
        policy_sha256,
        conditions,
        instance: document.instance.clone(),
        valid_until_unix_ms: document.valid_until_unix_ms,
        document: CheckedDocument::V1(over_v3),
    })
}

/// The v2 half of [`check_resource_targets`]: the instance, the policy lifetime, then per
/// target its resource, whether its step and importance resolve, and its tasks.
fn check_resource_targets_v2(
    parsed: &ParsedResourceTargets,
    document: &ResourceTargetsDocumentV2,
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    given: &GivenPoolReadings,
    time: EvaluationTime,
) -> Result<CheckedResourceTargets, ResourceTargetsError> {
    use ResourceTargetsRejectionReason as Reason;
    let at = |path: String, reason| rejected_at(&parsed.source_map, path, reason);
    let instance = facts
        .instances
        .iter()
        .find(|instance| instance.instance_id == document.instance)
        .ok_or_else(|| at("/instance".to_owned(), Reason::UnknownInstance))?;
    if let Some(valid_until) = document.valid_until_unix_ms
        && (valid_until <= time.unix_ms
            || valid_until
                > time
                    .unix_ms
                    .saturating_add(MAX_RESOURCE_TARGETS_VALIDITY_MS))
    {
        return Err(at(
            "/valid_until_unix_ms".to_owned(),
            Reason::ValidityOutOfRange,
        ));
    }
    let mut resolved = Vec::with_capacity(document.targets.len());
    for (index, target) in document.targets.iter().enumerate() {
        resolved.push(
            check_target_v2(catalog, target, instance)
                .map_err(|(reason, path)| at(format!("/targets/{index}{path}"), reason))?,
        );
    }
    let canonical = canonical_serialized(document).map_err(|_| {
        ResourceTargetsError::Internal(PolicyCode::ResourceTargetsCanonicalEncodeFailed.code())
    })?;
    let policy_sha256 = format!("sha256:{:x}", Sha256::digest(canonical));
    let projected =
        project_time_validity(catalog, facts, time).map_err(ResourceTargetsError::Evaluation)?;
    let conditions = document
        .targets
        .iter()
        .zip(&resolved)
        .map(|(target, (pool, fact_key))| {
            let TargetCondition::AtLeast { amount } = target.condition;
            ResourceTargetCondition {
                target_id: target.id.clone(),
                // #503 GOAL-1 (fix round 1): the target's own name of its pool, as in the v1 check.
                resource: target.resource.clone(),
                fact_key: fact_key.clone(),
                state: match observe_target(&projected, given, instance, pool, fact_key, time) {
                    TargetObservation::Known {
                        current,
                        observed_at_unix_ms,
                        ..
                    } => ResourceTargetConditionState::Computed {
                        current,
                        observed_at_unix_ms,
                        gap: amount.saturating_sub(current.unsigned_abs()),
                    },
                    TargetObservation::Pending { reason } => {
                        ResourceTargetConditionState::AwaitingObservation { reason }
                    }
                },
            }
        })
        .collect();
    Ok(CheckedResourceTargets {
        rows: encode_rows_v2(document, &policy_sha256),
        policy_sha256,
        conditions,
        instance: document.instance.clone(),
        valid_until_unix_ms: document.valid_until_unix_ms,
        document: CheckedDocument::V2(Box::new(document.clone())),
    })
}

/// The entry's check of one v2 target: its pool, then its step and importance (the target's
/// own, else the pool valuation's, else, #455 B3-P, the pool's `target_defaults`:
/// [`target_terms`]), then its named tasks, or, without `tasks`, whether any task of the instance
/// produces the pool. A refusal names its reason and its path below the target. #455 SL2 (register
/// §1.547): a target on a pool that writes `spend_line` is the pool's line ([`line_pool`]): it
/// carries `at_least` and no term of its own, so a `scale`, an `importance_milli` or `tasks`
/// written on it is `unknown_field` at that member, the first of them in this order, and it needs
/// no task of the instance that produces the pool.
fn check_target_v2<'a>(
    catalog: &'a CompiledCatalog,
    target: &ResourceTargetSpecV2,
    instance: &InstanceSnapshot,
) -> Result<(&'a PoolSpec, String), (ResourceTargetsRejectionReason, String)> {
    use ResourceTargetsRejectionReason as Reason;
    let (pool, fact_key) = resolve_target_pool(catalog, &target.resource, instance)?;
    if line_pool(pool) {
        let members = [
            ("scale", target.scale.is_some()),
            ("importance_milli", target.importance_milli.is_some()),
            ("tasks", target.tasks.is_some()),
        ];
        return match members.into_iter().find(|(_, written)| *written) {
            Some((member, _)) => Err((Reason::UnknownField, format!("/{member}"))),
            None => Ok((pool, fact_key)),
        };
    }
    match target_terms(target, pool) {
        Err(MissingTerm::Scale) => return Err((Reason::MissingField, "/scale".to_owned())),
        Err(MissingTerm::Importance) => {
            return Err((Reason::MissingField, "/importance_milli".to_owned()));
        }
        Ok(_) => {}
    }
    match &target.tasks {
        Some(tasks) => {
            for (index, task_id) in tasks.iter().enumerate() {
                resolve_target_task(catalog, pool, task_id, instance)
                    .map_err(|reason| (reason, format!("/tasks/{index}")))?;
            }
        }
        None => {
            let produced = catalog.catalog().tasks.tasks.iter().any(|task| {
                task_on_instance(task, instance).is_ok() && per_run_production(task, &pool.id) >= 1
            });
            if !produced {
                return Err((Reason::UnmappedTask, "/resource".to_owned()));
            }
        }
    }
    Ok((pool, fact_key))
}

/// A v2 target term that resolves to nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MissingTerm {
    /// No `scale` on the target, no `valuation` and no `target_defaults` on the pool.
    Scale,
    /// No `importance_milli` on the target, no `valuation.gap` and no `target_defaults` on the
    /// pool.
    Importance,
}

/// #455 B3-P (register §1.522): the gap step `S` and the importance `I` the pool gives a target that
/// carries none of its own, each `None` when the pool gives none: its valuation's `scale` and
/// `gap.weight_milli`, else its `target_defaults` (which only a pool without a valuation writes).
/// The one place the pool's part of a target's terms is read: [`target_terms`], the targetable
/// list and the step [`weigh_production`] divides by all take it from here, at every evaluation
/// from the catalog in force, so nothing of it is copied into a stored goal.
fn pool_target_terms(pool: &PoolSpec) -> (Option<u64>, Option<u64>) {
    let valuation = pool.declared_valuation();
    let defaults = pool.target_defaults.as_ref();
    (
        valuation
            .map(|valuation| valuation.scale)
            .or_else(|| defaults.map(|defaults| defaults.scale)),
        valuation
            .and_then(|valuation| valuation.gap.as_ref())
            .map(|gap| u64::from(gap.weight_milli))
            .or_else(|| defaults.map(|defaults| defaults.importance_milli)),
    )
}

/// #455 SL2 (register §1.547; `contracts/resource-targets.md`, "A pool's line"): whether a stored
/// target on `pool` is the pool's line: the pool writes `spend_line` (#455 SL1), which it writes only
/// without a valuation and without `target_defaults`, so [`pool_target_terms`] gives it nothing. The
/// one place the difference is read, from the catalog in force: a line carries `at_least` alone and
/// needs no producer ([`check_target_v2`], the v1 check), the targetable list names its pool with
/// neither term required ([`listed_terms`]), and the evaluation weighs no line and (#455 SL3) hands
/// each line in effect to the benefit gate ([`weighed_policies_and_lines`]).
fn line_pool(pool: &PoolSpec) -> bool {
    pool.spend_line.is_some()
}

/// #455 RR4b-L (register §1.562; `contracts/resource-targets.md`, "A pool's line"): the catalogue
/// pool a stored target on `resource` of `instance` is the line of, as `catalog` resolves it for
/// the instance (`target_pool`): the pool when it writes `spend_line` (`line_pool`), else none.
/// The one public reading of the check: the evaluation's walk leaves such a target out of what it
/// weighs and reads it as a line in effect by it (`weighed_policies_and_lines`), and the goal
/// page's part `lines` marks it by it.
pub fn line_pool_of<'a>(
    catalog: &'a CompiledCatalog,
    resource: &str,
    instance: &InstanceSnapshot,
) -> Option<&'a PoolSpec> {
    target_pool(catalog, resource, instance).filter(|pool| line_pool(pool))
}

/// #455 SL2 (register §1.547; `contracts/resource-targets.md`, "A pool's line"): the step and the
/// importance the targetable list gives `pool` as its defaults: [`pool_target_terms`], or, on a
/// line's pool ([`line_pool`]), its `spend_line`'s `scale` and `price_milli`, the numbers a line is
/// pressed by, read from the catalog in force and never written in a target. `None` where a target
/// must state its own.
fn listed_terms(pool: &PoolSpec) -> (Option<u64>, Option<u64>) {
    match &pool.spend_line {
        Some(line) => (Some(line.scale), Some(line.price_milli)),
        None => pool_target_terms(pool),
    }
}

/// A v2 target's gap step `S` and importance `I`: the target's own, else the pool valuation's
/// `scale` and `gap.weight_milli`, else (#455 B3-P) the pool's `target_defaults`
/// ([`pool_target_terms`]). The rule needs no resolution: `shortfall_linear`, the only one, is also
/// what an absent rule and an absent gap block mean.
fn target_terms(target: &ResourceTargetSpecV2, pool: &PoolSpec) -> Result<(u64, u64), MissingTerm> {
    let (pool_scale, pool_importance) = pool_target_terms(pool);
    let scale = target.scale.or(pool_scale).ok_or(MissingTerm::Scale)?;
    let importance = target
        .importance_milli
        .or(pool_importance)
        .ok_or(MissingTerm::Importance)?;
    Ok((scale, importance))
}

/// One target resolved against a catalog for one instance: its pool, the pool's inventory
/// fact key and, per named task, the expected effective production of one run (`r_k`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedTarget<'a> {
    pub(crate) pool: &'a PoolSpec,
    pub(crate) fact_key: String,
    pub(crate) per_task: Vec<(String, u128)>,
}

/// Resolves `target` for `instance`: its pool, then each task, the first refusal winning.
/// The entry check and the evaluator share both halves, so both judge a target alike. A
/// refusal names its reason and its path below the target. #455 SL2 (register §1.547): a v1
/// target always writes its own `scale`, `importance_milli` and `tasks`, which a line does not
/// carry, so one on a pool that writes `spend_line` ([`line_pool`]) is `unknown_field` at its
/// `scale`, before its tasks.
pub(crate) fn resolve_target<'a>(
    catalog: &'a CompiledCatalog,
    target: &ResourceTargetSpec,
    instance: &InstanceSnapshot,
) -> Result<ResolvedTarget<'a>, (ResourceTargetsRejectionReason, String)> {
    let (pool, fact_key) = resolve_target_pool(catalog, &target.resource, instance)?;
    if line_pool(pool) {
        return Err((
            ResourceTargetsRejectionReason::UnknownField,
            "/scale".to_owned(),
        ));
    }
    let mut per_task = Vec::with_capacity(target.tasks.len());
    for (index, task_id) in target.tasks.iter().enumerate() {
        let per_run = resolve_target_task(catalog, pool, task_id, instance)
            .map_err(|reason| (reason, format!("/tasks/{index}")))?;
        per_task.push((task_id.clone(), per_run));
    }
    Ok(ResolvedTarget {
        pool,
        fact_key,
        per_task,
    })
}

/// #503 GOAL-1 (0.12.88; `contracts/resource-targets.md`, "A target's pool"): the id the game
/// root's files give the catalog pool `pool_id`. The composition names a pool it copies to two or
/// more instances `<id>@<alias>` in each copy; such a copy's id is `<id>`, every other id is itself.
fn file_pool_id(pool_id: &str) -> &str {
    pool_id.split_once('@').map_or(pool_id, |(id, _)| id)
}

/// #503 GOAL-1 (0.12.88; `contracts/resource-targets.md`, "A target's pool"): the one function that
/// gives the catalog pool a target's `resource` names for `instance`. A target names its pool as the
/// game root's files write it, a scheduling identifier: for the instance that is the catalog pool of
/// that id whose scope covers it, else the instance's composed copy `<id>@<alias>` (the rule
/// `InstancePoolLines` reads the per-instance lines by), else the first pool of the catalog the files
/// name so (whose scope then refuses it). A text that is no identifier, a copy's id among them, names
/// no pool. With no copy in the catalog this is the pool of that id, as before. Every reader of a
/// target's `resource` takes its pool from here: [`resolve_target_pool`] (the entry check of a
/// document, the targetable list, the view's conditions and the evaluation), [`weighed_tasks`],
/// `v3::lapsed_coverage` and `v3::pool_capacity`.
pub(crate) fn target_pool<'a>(
    catalog: &'a CompiledCatalog,
    resource: &str,
    instance: &InstanceSnapshot,
) -> Option<&'a PoolSpec> {
    if !valid_identifier(resource) {
        return None;
    }
    let pools = &catalog.catalog().pools.pools;
    let copy = format!("{resource}@{}", instance.instance_id);
    pools
        .iter()
        .find(|pool| pool.id == resource && scope_matches_instance(&pool.scope, instance))
        .or_else(|| pools.iter().find(|pool| pool.id == copy))
        .or_else(|| pools.iter().find(|pool| file_pool_id(&pool.id) == resource))
}

/// The pool half of [`resolve_target`]: the target's pool `resource` (#503 GOAL-1: as
/// [`target_pool`] gives it for `instance`) and its inventory fact key, or the refusal at
/// `/resource`.
pub(crate) fn resolve_target_pool<'a>(
    catalog: &'a CompiledCatalog,
    resource: &str,
    instance: &InstanceSnapshot,
) -> Result<(&'a PoolSpec, String), (ResourceTargetsRejectionReason, String)> {
    use ResourceTargetsRejectionReason as Reason;
    let pool = target_pool(catalog, resource, instance)
        .ok_or_else(|| (Reason::UnknownResource, "/resource".to_owned()))?;
    // #455 P2 (register §1.505, ruling 7): a pool read from rows of a list is observable, under
    // its list's key; its inventory is the reading the host gave it ([`observe_target`]).
    let fact_key = match &pool.observation {
        ObservationRef::Fact { fact_key } | ObservationRef::ListRows { fact_key, .. } => fact_key,
        ObservationRef::Outcome { .. } => {
            return Err((Reason::ResourceNotObservable, "/resource".to_owned()));
        }
    };
    if !(fact_key.starts_with("resource.") || fact_key.starts_with("inventory.")) {
        return Err((Reason::ResourceNotObservable, "/resource".to_owned()));
    }
    if !scope_matches_instance(&pool.scope, instance) {
        return Err((Reason::ResourceOutOfScope, "/resource".to_owned()));
    }
    Ok((pool, fact_key.clone()))
}

/// The task half of [`resolve_target`]: one run's expected effective production of `pool`
/// in milli-units (`r_k > 0`) by `task_id` on `instance`, or why it cannot serve the target.
pub(crate) fn resolve_target_task(
    catalog: &CompiledCatalog,
    pool: &PoolSpec,
    task_id: &str,
    instance: &InstanceSnapshot,
) -> Result<u128, ResourceTargetsRejectionReason> {
    let task = target_task(catalog, task_id, instance)?;
    let per_run = per_run_production(task, &pool.id);
    if per_run == 0 {
        return Err(ResourceTargetsRejectionReason::UnmappedTask);
    }
    Ok(per_run)
}

/// One run's production in milli-units. Integer declarations retain their established
/// `floor(amount * confidence / 1000)` contribution; explicit expectations are already
/// probability/batch adjusted and are not multiplied by evidence confidence.
fn per_run_production(task: &TaskSpec, pool_id: &str) -> u128 {
    per_run_yield(&task.produces, pool_id)
}

/// [`per_run_production`] from a task's yield declaration alone. SS-2b: an entry whose `amount` is
/// pending declares no yield here (it only makes a judged candidate's net benefit unknown).
pub(crate) fn per_run_yield(produces: &[ResourceEffectSpec], pool_id: &str) -> u128 {
    produces
        .iter()
        .filter(|effect| effect.pool_id == pool_id && !effect.is_pending())
        .map(|effect| match effect.expected_amount_milli {
            Some(amount) => u128::from(amount),
            None => {
                u128::from(effect.units().expect("compiled integer effect"))
                    * u128::from(effect.confidence_milli)
                    / 1_000
                    * 1_000
            }
        })
        // At most 128 effects, each a canonical integer times 1000: this fits u128.
        .sum()
}

/// The catalog task `task_id` when it exists, its scope covers `instance` and no instance
/// override of `instance` disables it. #503 GOAL-1 (ruling 3): a target names a task by a
/// scheduling identifier, as a record keeps it; a composed copy's id `<id>@<alias>` is none, so it
/// is `unknown_task`, never a row the record's reader refuses. Naming a rule as the file writes it
/// is left: the readers of `tasks` compare it with the catalog's task ids in more places than this.
fn target_task<'a>(
    catalog: &'a CompiledCatalog,
    task_id: &str,
    instance: &InstanceSnapshot,
) -> Result<&'a TaskSpec, ResourceTargetsRejectionReason> {
    use ResourceTargetsRejectionReason as Reason;
    if !valid_identifier(task_id) {
        return Err(Reason::UnknownTask);
    }
    let task = catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .ok_or(Reason::UnknownTask)?;
    task_on_instance(task, instance)?;
    Ok(task)
}

/// Whether `task` can run on `instance`: its scope covers it and no instance override of
/// `instance` disables it.
fn task_on_instance(
    task: &TaskSpec,
    instance: &InstanceSnapshot,
) -> Result<(), ResourceTargetsRejectionReason> {
    use ResourceTargetsRejectionReason as Reason;
    if !scope_matches_instance(&task.scope, instance) {
        return Err(Reason::TaskOutOfScope);
    }
    if task
        .instance_overrides
        .iter()
        .any(|entry| entry.instance_id == instance.instance_id && entry.enabled.0 == Some(false))
    {
        return Err(Reason::TaskDisabled);
    }
    Ok(())
}

/// A target's inventory as the time-validity projection shows it to one instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetObservation {
    Known {
        current: i64,
        observed_at_unix_ms: u64,
        fresh_until_unix_ms: Option<u64>,
        /// Workflow #522 BOOK-B4a-2: whether `current` comes from the key's booked value in the
        /// instance's resource book.
        booked: bool,
    },
    Pending {
        reason: ResourceTargetPendingReason,
    },
}

/// Reads the most specific inline record of the target's inventory fact that `instance` can
/// see in `projected_facts` (already time-validity projected). Known needs a non-negative
/// integer, a positive confidence (at least the pool's minimum for a ledger-fact pool) and an
/// unexpired record; otherwise the first failing reason in the order missing,
/// low_confidence, expired, invalid_value. A known inventory of a `ledger_fact` pool is
/// projected by the pool's regeneration rule (Workflow #390 POOL-1). The entry check and the
/// evaluator share it. #455 P2 (register §1.505, ruling 7): a pool read from rows of a list reads
/// no fact: its inventory is the reading the host gave it (`given`, as the timeline's resets leave
/// it), its observation and expiry the list's, or awaits observation with that reading's reason.
/// Workflow #522 BOOK-B4a-2: of a key whose resource book row (`given`) is in force, the booked
/// value, projected from when it was last set; its observation and expiry stay its record's. One
/// whose row stopped reads its record here and is left to the caller's unread pools
/// ([`unless_unread`]), so a caller without them (the reading faces) must be given no books, or ask
/// the row's state before the amount as [`pool_booked`] does (BOOK-B5-1).
pub(crate) fn observe_target(
    projected_facts: &EvaluationFacts,
    given: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    pool: &PoolSpec,
    fact_key: &str,
    time: EvaluationTime,
) -> TargetObservation {
    use ResourceTargetPendingReason as Reason;
    if let ObservationRef::ListRows { .. } = &pool.observation {
        return observe_given(projected_facts, given, pool, time);
    }
    let Some(fact) = target_fact(projected_facts, instance, fact_key) else {
        return TargetObservation::Pending {
            reason: Reason::Missing,
        };
    };
    let minimum_confidence = match pool.value_source {
        PoolValueSource::LedgerFact {
            minimum_confidence_milli,
        } => minimum_confidence_milli.max(1),
        PoolValueSource::StaticSnapshot => 1,
    };
    if fact.confidence_milli < minimum_confidence {
        return TargetObservation::Pending {
            reason: Reason::LowConfidence,
        };
    }
    if fact
        .expires_at_unix_ms
        .is_some_and(|expires| time.unix_ms > expires)
    {
        return TargetObservation::Pending {
            reason: Reason::Expired,
        };
    }
    let booked = given.books().booked(fact);
    match fact.value {
        FactValue::Integer(read) if read >= 0 => {
            let (current, set_at_unix_ms) = booked.unwrap_or((read, fact.observed_at_unix_ms));
            match live_pool_inventory(projected_facts, pool, current, set_at_unix_ms, time) {
                Ok((current, capacity_fresh_until)) => TargetObservation::Known {
                    current,
                    observed_at_unix_ms: fact.observed_at_unix_ms,
                    fresh_until_unix_ms: min_expiry(fact.expires_at_unix_ms, capacity_fresh_until),
                    booked: booked.is_some(),
                },
                Err(reason) => TargetObservation::Pending { reason },
            }
        }
        _ => TargetObservation::Pending {
            reason: Reason::InvalidValue,
        },
    }
}

/// The record of `fact_key` [`observe_target`] reads: the most specific one `instance` can see.
fn target_fact<'f>(
    projected_facts: &'f EvaluationFacts,
    instance: &InstanceSnapshot,
    fact_key: &str,
) -> Option<&'f ObservedFact> {
    projected_facts
        .facts
        .iter()
        .filter(|fact| fact.fact_key == fact_key && scope_matches_instance(&fact.scope, instance))
        .max_by_key(|fact| activity_scope_specificity(&fact.scope))
}

/// #455 RR3c (register §1.543): `observed`, an evaluation's observation of `pool` as a target's
/// inventory, unless the production told under a goal's gap on the pool since its reading has
/// left it unread (`unread`, [`crate::evaluator::produced_unread`], the judgement the evaluation's
/// pool values read): a reading that would be known is then pending with the reason a stale
/// reading gives (`expired`), so the target weighs nothing and its gap is unknown (no goal term of
/// `run_cap`, no `gap_remaining`). A pending observation keeps its own reason. Workflow #522
/// BOOK-B4a-2: a pool whose key's row stopped is one of `unread` too.
fn unless_unread(
    observed: TargetObservation,
    pool: &PoolSpec,
    unread: &BTreeSet<String>,
) -> TargetObservation {
    match observed {
        TargetObservation::Known { .. } if unread.contains(&pool.id) => {
            TargetObservation::Pending {
                reason: pending_reason(UnknownReason::FactStale),
            }
        }
        observed => observed,
    }
}

/// #455 P2: [`observe_target`] of a pool read from rows of a list, from the reading the host gave
/// it: unknown with its reason (`missing` without one, `low_confidence`, `invalid_value`), expired
/// past the list's expiry, else known, the number projected by the pool's regeneration rule as a
/// fact reading's is ([`live_pool_inventory`]).
fn observe_given(
    projected_facts: &EvaluationFacts,
    given: &GivenPoolReadings,
    pool: &PoolSpec,
    time: EvaluationTime,
) -> TargetObservation {
    use ResourceTargetPendingReason as Reason;
    let (value, observed_at_unix_ms, expires_at_unix_ms) =
        match given.get(&pool.id).map(|reading| reading.state) {
            None => {
                return TargetObservation::Pending {
                    reason: Reason::Missing,
                };
            }
            Some(GivenReadingState::Unknown(unknown)) => {
                return TargetObservation::Pending {
                    reason: pending_reason(unknown.reason()),
                };
            }
            Some(GivenReadingState::Read {
                value,
                observed_at_unix_ms,
                expires_at_unix_ms,
            }) => (value, observed_at_unix_ms, expires_at_unix_ms),
        };
    if expires_at_unix_ms.is_some_and(|expires| time.unix_ms > expires) {
        return TargetObservation::Pending {
            reason: Reason::Expired,
        };
    }
    let Ok(current) = i64::try_from(value) else {
        return TargetObservation::Pending {
            reason: Reason::InvalidValue,
        };
    };
    match live_pool_inventory(projected_facts, pool, current, observed_at_unix_ms, time) {
        Ok((current, capacity_fresh_until)) => TargetObservation::Known {
            current,
            observed_at_unix_ms,
            fresh_until_unix_ms: min_expiry(expires_at_unix_ms, capacity_fresh_until),
            booked: false,
        },
        Err(reason) => TargetObservation::Pending { reason },
    }
}

/// The reason a target's inventory awaits observation for a reading's `unknown_reason`.
fn pending_reason(unknown_reason: UnknownReason) -> ResourceTargetPendingReason {
    match unknown_reason {
        UnknownReason::FactMissing => ResourceTargetPendingReason::Missing,
        UnknownReason::FactLowConfidence => ResourceTargetPendingReason::LowConfidence,
        UnknownReason::FactExpired | UnknownReason::FactStale => {
            ResourceTargetPendingReason::Expired
        }
        _ => ResourceTargetPendingReason::InvalidValue,
    }
}

/// The earlier of two optional expiries.
fn min_expiry(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(value), None) | (None, Some(value)) => Some(value),
        (None, None) => None,
    }
}

/// Workflow #390 POOL-1: a `ledger_fact` pool's inventory at `time` is its observation (the base
/// a reading resets) projected by the pool's regeneration rule, as the pool's own value is: each
/// complete period since the observation adds `amount`, up to `capacity`. A static snapshot
/// pool's fact, a nonregenerating pool and an observation above capacity are read as observed.
/// #386 CF-5: a capacity read from its fact is read in `projected_facts` as the evaluator reads
/// it, and the end of its freshness is returned too; a capacity fact that gives no capacity
/// leaves the inventory awaiting observation, with that fact's reason (`missing`,
/// `low_confidence`, `expired`, `invalid_value`): there is no constant to fall back on.
fn live_pool_inventory(
    projected_facts: &EvaluationFacts,
    pool: &PoolSpec,
    current: i64,
    observed_at_unix_ms: u64,
    time: EvaluationTime,
) -> Result<(i64, Option<u64>), ResourceTargetPendingReason> {
    if pool.value_source.is_static() {
        return Ok((current, None));
    }
    let bound = pool_bound(pool, projected_facts, time).map_err(pending_reason)?;
    let Ok(value) = u64::try_from(current) else {
        return Ok((current, bound.fresh_until()));
    };
    let base = PoolValueSnapshot {
        pool_id: pool.id.clone(),
        value,
        observed_at_unix_ms,
    };
    let projected = project_pool_value(pool, bound, &base, time.unix_ms)
        .ok()
        .and_then(|projected| i64::try_from(projected).ok())
        .unwrap_or(current);
    Ok((projected, bound.fresh_until()))
}

const ROW_KIND: &str = "row";
const ROW_POLICY: &str = "policy";
const ROW_TARGET: &str = "target";
const ROW_TASK: &str = "task";

/// Encodes a checked document as the stored rows: the `policy` header, then one `target` row
/// per target and one `task` row per task reference, both in document order.
pub(crate) fn encode_rows(
    document: &ResourceTargetsDocument,
    policy_sha256: &str,
) -> Vec<BTreeMap<String, ContractFactScalar>> {
    let text = |value: &str| ContractFactScalar::String(value.to_owned());
    let integer =
        |value: u64| ContractFactScalar::Integer(i64::try_from(value).unwrap_or(i64::MAX));
    let mut rows = vec![BTreeMap::from([
        (ROW_KIND.to_owned(), text(ROW_POLICY)),
        ("schema_version".to_owned(), text(&document.schema_version)),
        ("instance".to_owned(), text(&document.instance)),
        ("policy_sha256".to_owned(), text(policy_sha256)),
    ])];
    for target in &document.targets {
        let TargetCondition::AtLeast { amount } = target.condition;
        rows.push(BTreeMap::from([
            (ROW_KIND.to_owned(), text(ROW_TARGET)),
            ("id".to_owned(), text(&target.id)),
            ("resource".to_owned(), text(&target.resource)),
            ("at_least".to_owned(), integer(amount)),
            ("scale".to_owned(), integer(target.scale)),
            (
                "importance_milli".to_owned(),
                integer(target.importance_milli),
            ),
            ("rule".to_owned(), text(rule_name(target.rule))),
            ("mode".to_owned(), text(mode_name(target.apply.mode))),
            ("weight".to_owned(), text(weight_name(target.apply.weight))),
        ]));
    }
    for target in &document.targets {
        for task in &target.tasks {
            rows.push(BTreeMap::from([
                (ROW_KIND.to_owned(), text(ROW_TASK)),
                ("target".to_owned(), text(&target.id)),
                ("task".to_owned(), text(task)),
            ]));
        }
    }
    rows
}

/// The optional fields of a v2 `target` row, stored exactly when the document states them.
const ROW_TARGET_V2_OPTIONAL: [&str; 4] = ["scale", "importance_milli", "rule", "manual_offset"];

/// Encodes a checked v2 document as the stored rows: the `policy` header, one `target` row per
/// target with the optional fields it states, and one `task` row per task reference; a target
/// without `tasks` has no task row.
pub(crate) fn encode_rows_v2(
    document: &ResourceTargetsDocumentV2,
    policy_sha256: &str,
) -> Vec<BTreeMap<String, ContractFactScalar>> {
    let text = |value: &str| ContractFactScalar::String(value.to_owned());
    let integer =
        |value: u64| ContractFactScalar::Integer(i64::try_from(value).unwrap_or(i64::MAX));
    let mut rows = vec![BTreeMap::from([
        (ROW_KIND.to_owned(), text(ROW_POLICY)),
        ("schema_version".to_owned(), text(&document.schema_version)),
        ("instance".to_owned(), text(&document.instance)),
        ("policy_sha256".to_owned(), text(policy_sha256)),
    ])];
    for target in &document.targets {
        let TargetCondition::AtLeast { amount } = target.condition;
        let mut row = BTreeMap::from([
            (ROW_KIND.to_owned(), text(ROW_TARGET)),
            ("id".to_owned(), text(&target.id)),
            ("resource".to_owned(), text(&target.resource)),
            ("at_least".to_owned(), integer(amount)),
            ("mode".to_owned(), text(mode_name(target.apply.mode))),
            ("weight".to_owned(), text(weight_name(target.apply.weight))),
        ]);
        if let Some(scale) = target.scale {
            row.insert("scale".to_owned(), integer(scale));
        }
        if let Some(importance_milli) = target.importance_milli {
            row.insert("importance_milli".to_owned(), integer(importance_milli));
        }
        if let Some(rule) = target.rule {
            row.insert("rule".to_owned(), text(rule_name(rule)));
        }
        if let Some(manual_offset) = target.apply.manual_offset {
            row.insert(
                "manual_offset".to_owned(),
                text(manual_offset_name(manual_offset)),
            );
        }
        rows.push(row);
    }
    for target in &document.targets {
        for task in target.tasks.iter().flatten() {
            rows.push(BTreeMap::from([
                (ROW_KIND.to_owned(), text(ROW_TASK)),
                ("target".to_owned(), text(&target.id)),
                ("task".to_owned(), text(task)),
            ]));
        }
    }
    rows
}

/// A stored policy read back from its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedResourceTargets {
    pub(crate) policy_sha256: String,
    pub(crate) targets: Vec<ResourceTargetSpec>,
}

/// Why stored rows cannot be read; the evaluator degrades only that instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowsDecodeError {
    UnsupportedSchemaVersion,
    MalformedRows,
    InstanceMismatch,
}

impl RowsDecodeError {
    pub(crate) const fn code(self) -> Code {
        match self {
            Self::UnsupportedSchemaVersion => SharedCode::UnsupportedSchemaVersion.code(),
            Self::MalformedRows => PolicyCode::MalformedRows.code(),
            Self::InstanceMismatch => RuntimeErrorCode::InstanceMismatch.code(),
        }
    }
}

/// Strictly decodes the rows of `instance_id`'s stored policy: exactly one leading header of
/// a known version naming that instance, known row kinds with exactly their fields and
/// types, bounded values, scheduling identifiers for target, resource and task ids, unique
/// targets, and task rows that name an earlier target and reference each task once.
pub(crate) fn decode_rows(
    rows: &[BTreeMap<String, FactScalar>],
    instance_id: &str,
) -> Result<DecodedResourceTargets, RowsDecodeError> {
    use RowsDecodeError::{InstanceMismatch, MalformedRows, UnsupportedSchemaVersion};
    let text = |row: &BTreeMap<String, FactScalar>, field: &str| match row.get(field) {
        Some(FactScalar::String(value)) => Ok(value.clone()),
        _ => Err(MalformedRows),
    };
    let amount =
        |row: &BTreeMap<String, FactScalar>, field: &str, maximum: u64| match row.get(field) {
            Some(FactScalar::Integer(value)) => u64::try_from(*value)
                .ok()
                .filter(|value| (1..=maximum).contains(value))
                .ok_or(MalformedRows),
            _ => Err(MalformedRows),
        };
    let fields = |row: &BTreeMap<String, FactScalar>, expected: &[&str]| {
        row.len() == expected.len() && expected.iter().all(|field| row.contains_key(*field))
    };
    let (header, body) = rows.split_first().ok_or(MalformedRows)?;
    if text(header, ROW_KIND)? != ROW_POLICY {
        return Err(MalformedRows);
    }
    if text(header, "schema_version")? != RESOURCE_TARGETS_SCHEMA_VERSION {
        return Err(UnsupportedSchemaVersion);
    }
    if !fields(
        header,
        &[ROW_KIND, "schema_version", "instance", "policy_sha256"],
    ) {
        return Err(MalformedRows);
    }
    let policy_sha256 = text(header, "policy_sha256")?;
    if policy_sha256.strip_prefix("sha256:").is_none_or(|digest| {
        digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }) {
        return Err(MalformedRows);
    }
    if text(header, "instance")? != instance_id {
        return Err(InstanceMismatch);
    }
    let mut targets: Vec<ResourceTargetSpec> = Vec::new();
    let mut tasks = BTreeSet::new();
    for row in body {
        match text(row, ROW_KIND)?.as_str() {
            ROW_TARGET => {
                if !fields(
                    row,
                    &[
                        ROW_KIND,
                        "id",
                        "resource",
                        "at_least",
                        "scale",
                        "importance_milli",
                        "rule",
                        "mode",
                        "weight",
                    ],
                ) || targets.len() >= MAX_RESOURCE_TARGETS
                {
                    return Err(MalformedRows);
                }
                let id = text(row, "id")?;
                let resource = text(row, "resource")?;
                if !valid_identifier(&id)
                    || !valid_identifier(&resource)
                    || targets.iter().any(|target| target.id == id)
                {
                    return Err(MalformedRows);
                }
                targets.push(ResourceTargetSpec {
                    id,
                    resource,
                    condition: TargetCondition::AtLeast {
                        amount: amount(row, "at_least", MAX_RESOURCE_TARGET_AMOUNT)?,
                    },
                    scale: amount(row, "scale", MAX_RESOURCE_TARGET_AMOUNT)?,
                    importance_milli: amount(row, "importance_milli", MAX_RESOURCE_TARGET_MILLI)?,
                    rule: match text(row, "rule")?.as_str() {
                        "shortfall_linear" => TargetRule::ShortfallLinear,
                        _ => return Err(MalformedRows),
                    },
                    apply: TargetApplication {
                        mode: match text(row, "mode")?.as_str() {
                            "adjust" => TargetMode::Adjust,
                            "override" => TargetMode::Override,
                            _ => return Err(MalformedRows),
                        },
                        weight: match text(row, "weight")?.as_str() {
                            "score_stage" => TargetWeight::ScoreStage,
                            _ => return Err(MalformedRows),
                        },
                    },
                    tasks: Vec::new(),
                });
            }
            ROW_TASK => {
                if !fields(row, &[ROW_KIND, "target", "task"]) {
                    return Err(MalformedRows);
                }
                let target_id = text(row, "target")?;
                let task = text(row, "task")?;
                let target = targets
                    .iter_mut()
                    .find(|target| target.id == target_id)
                    .ok_or(MalformedRows)?;
                if !valid_identifier(&task)
                    || target.tasks.len() >= MAX_TASKS_PER_RESOURCE_TARGET
                    || tasks.len() >= MAX_RESOURCE_TARGET_TASKS
                    || !tasks.insert(task.clone())
                {
                    return Err(MalformedRows);
                }
                target.tasks.push(task);
            }
            _ => return Err(MalformedRows),
        }
    }
    if targets.iter().any(|target| target.tasks.is_empty()) {
        return Err(MalformedRows);
    }
    Ok(DecodedResourceTargets {
        policy_sha256,
        targets,
    })
}

/// Whether stored rows open with a `policy` header of the v2 version; every other record list
/// takes the v1 reader unchanged.
fn declares_v2_rows(rows: &[BTreeMap<String, FactScalar>]) -> bool {
    rows.first().is_some_and(|header| {
        matches!(header.get(ROW_KIND), Some(FactScalar::String(kind)) if kind == ROW_POLICY)
            && matches!(
                header.get("schema_version"),
                Some(FactScalar::String(version)) if version == RESOURCE_TARGETS_SCHEMA_VERSION_V2
            )
    })
}

/// A stored v2 policy read back from its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedResourceTargetsV2 {
    pub(crate) policy_sha256: String,
    pub(crate) targets: Vec<ResourceTargetSpecV2>,
}

/// Strictly decodes the rows of `instance_id`'s stored v2 policy: exactly one leading header of
/// the v2 version naming that instance, known row kinds with exactly their required fields and
/// types plus only the listed optional ones, bounded values, scheduling identifiers for target,
/// resource and task ids, unique targets and resources, `manual_offset` only in override mode,
/// task rows that name an earlier target and reference each task once, and at least one task
/// row for every override target.
pub(crate) fn decode_rows_v2(
    rows: &[BTreeMap<String, FactScalar>],
    instance_id: &str,
) -> Result<DecodedResourceTargetsV2, RowsDecodeError> {
    use RowsDecodeError::{InstanceMismatch, MalformedRows, UnsupportedSchemaVersion};
    let text = |row: &BTreeMap<String, FactScalar>, field: &str| match row.get(field) {
        Some(FactScalar::String(value)) => Ok(value.clone()),
        _ => Err(MalformedRows),
    };
    let amount =
        |row: &BTreeMap<String, FactScalar>, field: &str, maximum: u64| match row.get(field) {
            Some(FactScalar::Integer(value)) => u64::try_from(*value)
                .ok()
                .filter(|value| (1..=maximum).contains(value))
                .ok_or(MalformedRows),
            _ => Err(MalformedRows),
        };
    let optional_amount = |row: &BTreeMap<String, FactScalar>, field: &str, maximum: u64| {
        row.contains_key(field)
            .then(|| amount(row, field, maximum))
            .transpose()
    };
    let (header, body) = rows.split_first().ok_or(MalformedRows)?;
    if text(header, ROW_KIND)? != ROW_POLICY {
        return Err(MalformedRows);
    }
    if text(header, "schema_version")? != RESOURCE_TARGETS_SCHEMA_VERSION_V2 {
        return Err(UnsupportedSchemaVersion);
    }
    let header_fields = [ROW_KIND, "schema_version", "instance", "policy_sha256"];
    if header.len() != header_fields.len()
        || !header_fields
            .iter()
            .all(|field| header.contains_key(*field))
    {
        return Err(MalformedRows);
    }
    let policy_sha256 = text(header, "policy_sha256")?;
    if policy_sha256.strip_prefix("sha256:").is_none_or(|digest| {
        digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }) {
        return Err(MalformedRows);
    }
    if text(header, "instance")? != instance_id {
        return Err(InstanceMismatch);
    }
    let required = [ROW_KIND, "id", "resource", "at_least", "mode", "weight"];
    let mut targets: Vec<ResourceTargetSpecV2> = Vec::new();
    let mut tasks = BTreeSet::new();
    for row in body {
        match text(row, ROW_KIND)?.as_str() {
            ROW_TARGET => {
                if !required.iter().all(|field| row.contains_key(*field))
                    || !row.keys().all(|field| {
                        required.contains(&field.as_str())
                            || ROW_TARGET_V2_OPTIONAL.contains(&field.as_str())
                    })
                    || targets.len() >= MAX_RESOURCE_TARGETS
                {
                    return Err(MalformedRows);
                }
                let id = text(row, "id")?;
                let resource = text(row, "resource")?;
                if !valid_identifier(&id)
                    || !valid_identifier(&resource)
                    || targets
                        .iter()
                        .any(|target| target.id == id || target.resource == resource)
                {
                    return Err(MalformedRows);
                }
                let mode = match text(row, "mode")?.as_str() {
                    "adjust" => TargetMode::Adjust,
                    "override" => TargetMode::Override,
                    _ => return Err(MalformedRows),
                };
                let manual_offset = match row.get("manual_offset") {
                    None => None,
                    Some(_) if mode == TargetMode::Adjust => return Err(MalformedRows),
                    Some(_) => Some(match text(row, "manual_offset")?.as_str() {
                        "keep" => ManualOffset::Keep,
                        "supersede" => ManualOffset::Supersede,
                        _ => return Err(MalformedRows),
                    }),
                };
                targets.push(ResourceTargetSpecV2 {
                    id,
                    resource,
                    condition: TargetCondition::AtLeast {
                        amount: amount(row, "at_least", MAX_RESOURCE_TARGET_AMOUNT)?,
                    },
                    scale: optional_amount(row, "scale", MAX_RESOURCE_TARGET_AMOUNT)?,
                    importance_milli: optional_amount(
                        row,
                        "importance_milli",
                        MAX_RESOURCE_TARGET_MILLI,
                    )?,
                    rule: match row.get("rule") {
                        None => None,
                        Some(_) => match text(row, "rule")?.as_str() {
                            "shortfall_linear" => Some(TargetRule::ShortfallLinear),
                            _ => return Err(MalformedRows),
                        },
                    },
                    apply: TargetApplicationV2 {
                        mode,
                        weight: match text(row, "weight")?.as_str() {
                            "score_stage" => TargetWeight::ScoreStage,
                            _ => return Err(MalformedRows),
                        },
                        manual_offset,
                    },
                    tasks: None,
                });
            }
            ROW_TASK => {
                if row.len() != 3 || !row.contains_key("target") || !row.contains_key("task") {
                    return Err(MalformedRows);
                }
                let target_id = text(row, "target")?;
                let task = text(row, "task")?;
                let target = targets
                    .iter_mut()
                    .find(|target| target.id == target_id)
                    .ok_or(MalformedRows)?;
                let named = target.tasks.get_or_insert_with(Vec::new);
                if !valid_identifier(&task)
                    || named.len() >= MAX_TASKS_PER_RESOURCE_TARGET
                    || tasks.len() >= MAX_RESOURCE_TARGET_TASKS
                    || !tasks.insert(task.clone())
                {
                    return Err(MalformedRows);
                }
                named.push(task);
            }
            _ => return Err(MalformedRows),
        }
    }
    if targets
        .iter()
        .any(|target| target.apply.mode == TargetMode::Override && target.tasks.is_none())
    {
        return Err(MalformedRows);
    }
    Ok(DecodedResourceTargetsV2 {
        policy_sha256,
        targets,
    })
}

/// T1 task target score `min(⌊g·I·u / (S·U)⌋, 1_000_000)` in exact integer arithmetic, and
/// whether the cap applied; `None` for zero denominators or arithmetic overflow.
pub(crate) fn task_target_milli(
    gap: u64,
    importance_milli: u64,
    scale: u64,
    useful: u128,
    best_useful: u128,
) -> Option<(u64, bool)> {
    if scale == 0 || best_useful == 0 {
        return None;
    }
    let common = greatest_common_divisor(useful, best_useful);
    let numerator =
        (u128::from(gap) * u128::from(importance_milli)).checked_mul(useful / common)?;
    let quotient = numerator.checked_div(u128::from(scale).checked_mul(best_useful / common)?)?;
    let cap = u128::from(MAX_RESOURCE_TARGET_MILLI);
    Some(if quotient > cap {
        (MAX_RESOURCE_TARGET_MILLI, true)
    } else {
        (u64::try_from(quotient).ok()?, false)
    })
}

fn greatest_common_divisor(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

/// Add an exact score fraction. Reduction keeps ordinary catalog scales small; a
/// fraction outside u128 is an explicit evaluation failure, never a rounded zero.
fn add_score_fraction(
    sum: &mut (u128, u128),
    numerator: u128,
    denominator: u128,
) -> Result<(), &'static str> {
    const OVERFLOW: &str = "expected production score fraction overflow";
    if denominator == 0 {
        return Err("resource valuation step is zero");
    }
    let common = greatest_common_divisor(numerator, denominator);
    let (numerator, denominator) = (numerator / common, denominator / common);
    let common = greatest_common_divisor(sum.1, denominator);
    let left = sum.0.checked_mul(denominator / common).ok_or(OVERFLOW)?;
    let right = numerator.checked_mul(sum.1 / common).ok_or(OVERFLOW)?;
    let numerator = left.checked_add(right).ok_or(OVERFLOW)?;
    let denominator = sum.1.checked_mul(denominator / common).ok_or(OVERFLOW)?;
    let common = greatest_common_divisor(numerator, denominator);
    *sum = (numerator / common, denominator / common);
    Ok(())
}

fn quantity_units(milli: u128) -> String {
    if milli.is_multiple_of(1_000) {
        (milli / 1_000).to_string()
    } else {
        format!("{}.{:03}", milli / 1_000, milli % 1_000)
    }
}

/// One instance's own stored policy as the evaluator reads it (Workflow #308 RT-S1b).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TargetPolicyState {
    Active {
        policy_sha256: String,
        applied_at_unix_ms: u64,
        valid_until_unix_ms: u64,
        targets: Vec<ResourceTargetSpec>,
    },
    /// Past `valid_until_unix_ms`; the targets only name the candidates it no longer scores.
    Expired {
        policy_sha256: String,
        applied_at_unix_ms: u64,
        valid_until_unix_ms: u64,
        targets: Vec<ResourceTargetSpec>,
    },
    Unreadable {
        code: Code,
    },
    /// An active v2 policy (Workflow #335 S2b): the only state that enables resource weights.
    /// Workflow #455 G-R2a: a v3 record reads as this state too (no third evaluation path).
    ActiveV2 {
        policy_sha256: String,
        applied_at_unix_ms: u64,
        /// A v2 document's lifetime; for a v3 record the earliest own lifetime of its targets
        /// that have not lapsed, `None` when none of them has one.
        valid_until_unix_ms: Option<u64>,
        /// The targets that weigh: a v2 record's, or a v3 record's whose lifetime has not passed.
        targets: Vec<ResourceTargetSpecV2>,
        /// A v3 record's targets whose own lifetime has passed; always empty for a v2 record.
        lapsed: Vec<LapsedTarget>,
    },
    /// A v2 policy past `valid_until_unix_ms`: it weighs nothing and only names the candidates
    /// it would have weighed.
    ExpiredV2 {
        policy_sha256: String,
        applied_at_unix_ms: u64,
        valid_until_unix_ms: u64,
        targets: Vec<ResourceTargetSpecV2>,
    },
}

/// What the evaluator knows about one instance's resource target policy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct InstanceTargetPolicy {
    /// The instance-scoped record; `None` without one or for a withdrawal (`targets: []`).
    pub(crate) state: Option<TargetPolicyState>,
    /// A server- or game-scoped record of the key covering the instance, which only an
    /// ordinary publication before RT-S1a could have written: `(scope kind, observed_at)`.
    pub(crate) ignored: Option<(&'static str, u64)>,
    /// Workflow #455 RR3: the needs computed from the instance's stored records, as
    /// [`stack_record_needs`] stacked them on `state`; `None` without stored records.
    pub(crate) needs: Option<Box<StackedNeeds>>,
}

/// Workflow #455 RR3 (register §1.538, ruling 5; `contracts/resource-targets.md`, "Needs computed
/// from the records"): the needs computed for one instance and what [`stack_record_needs`] did
/// with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StackedNeeds {
    pub(crate) needs: InstanceRecordNeeds,
    /// The stock the stored target of each stacked pool asked, by the pool's file id; a pool
    /// without a stored target has none (0).
    stocks: BTreeMap<String, u64>,
    /// Whether the stored record is a v1 policy, on which nothing is stacked
    /// (`goal_records_not_stacked`).
    not_stacked: bool,
}

impl StackedNeeds {
    /// The stock the stored target on `resource` asked, 0 without one.
    fn stock(&self, resource: &str) -> u64 {
        self.stocks.get(resource).copied().unwrap_or(0)
    }

    /// #455 MAKE fix round 1 (register §1.558): the need stacked on the goal on `resource`, which
    /// its tiers split and its `goal_records_need` says: a stored goal's [`stored_part`], the need
    /// [`stack_record_needs`] added to it; a computed goal's the pool's whole need; `None` for a
    /// pool without one.
    fn stacked_need(&self, resource: &str) -> Option<PoolNeed> {
        let need = *self.needs.pools().get(resource)?;
        Some(if self.stocks.contains_key(resource) {
            stored_part(need)
        } else {
            need
        })
    }

    /// #455 MAKE (register §1.558; `contracts/resource-targets.md`, "Needs computed from the
    /// records"): when `target` is the goal the needs alone gave a pool of the kind
    /// [`PoolNeedKind::Making`] ([`landing_targets`]: no stored goal names the pool, so no stock was
    /// stacked on one), the pools of the recipe's `from` items, as the root's files write them,
    /// by which [`resolve_v2`] knows the pool's makers; `None` for every other target, a stored
    /// one on such a pool included, which keeps its own coverage.
    fn making_from(&self, target: &ResourceTargetSpecV2) -> Option<&[String]> {
        let computed = target.id == COMPUTED_TARGET_ID
            && target.tasks.is_none()
            && !self.stocks.contains_key(&target.resource);
        let making = self
            .needs
            .pools()
            .get(&target.resource)
            .is_some_and(|need| matches!(need.kind, PoolNeedKind::Making { .. }));
        (computed && making).then(|| self.needs.making_from(&target.resource))
    }
}

/// #455 MAKE fix round 1 (register §1.558; `contracts/resource-targets.md`, "Needs computed from
/// the records"): the part of `need` a stored goal on its pool stacks. On a pool of the kind
/// [`PoolNeedKind::Making`] the part its holding covers alone (`need − made`), as on a `Covered`
/// pool before the slice: the stored goal's `at_least`, gap, tiers, told gap and coverage are as
/// before, and the made part is asked only by the computed goal of the makers, where no stored goal
/// names the pool. Every other need whole.
fn stored_part(need: PoolNeed) -> PoolNeed {
    if let PoolNeedKind::Making { made } = need.kind {
        PoolNeed {
            need: need.need.saturating_sub(made),
            kind: PoolNeedKind::Covered,
        }
    } else {
        need
    }
}

/// The id of a target the computed needs give a pool no stored target names: in memory only,
/// never stored, never counted among a record's targets.
const COMPUTED_TARGET_ID: &str = "goal_records";

/// Workflow #455 RR3 (register §1.538, ruling 5; `contracts/resource-targets.md`, "Needs computed
/// from the records"): `policies` with the computed `needs` of each instance stacked on its stored
/// record, in memory, for one evaluation. On a pool the gap is `max(0, need + stock − held)`:
///
/// - an active v2 policy (a v2 record, or a v3 record's live targets): each target on a pool with
///   a computed need asks `stock + need` (its own `at_least` the stock, its own step and
///   importance kept; #455 MAKE fix round 1: on a pool whose need holds a made part, the part its
///   holding covers alone, [`stored_part`]), and each pool on which a need lands (an item without a
///   recipe) that no target names gains a target of `need` with the pool's own step and importance
///   (#455 MAKE: and each pool whose need holds a made part, [`landing_targets`]); the policy's
///   lifetime ends no later than the needs' freshness;
/// - no record, or one that holds no target: such a policy of the landing needs alone, its identity
///   `goal-records:<identity>` and its time the records' own;
/// - an expired v2 policy (every target lapsed): such a policy of the landing needs, the lapsed
///   targets kept as lapsed, so a candidate they covered says the expiry as before;
/// - a v1 policy, which weighs its named tasks alone, stacks nothing (`goal_records_not_stacked`);
///   an unreadable record stacks nothing either (`resource_target_policy_unreadable` says that the
///   instance runs base scheduling).
///
/// Nothing stored is rewritten, and no computed target counts among a record's sixteen. Needs of
/// an alias none of `instances` has are passed over.
pub(crate) fn stack_record_needs(
    mut policies: BTreeMap<String, InstanceTargetPolicy>,
    needs: &RecordNeeds,
    instances: &[InstanceSnapshot],
) -> BTreeMap<String, InstanceTargetPolicy> {
    for (instance_id, computed) in needs.iter() {
        if !instances
            .iter()
            .any(|instance| instance.instance_id == *instance_id)
        {
            continue;
        }
        let policy = policies.entry(instance_id.clone()).or_default();
        let mut stocks = BTreeMap::new();
        let mut not_stacked = false;
        let fresh_until_unix_ms = computed.fresh_until_unix_ms();
        policy.state = match policy.state.take() {
            None => Some(TargetPolicyState::ActiveV2 {
                policy_sha256: computed.policy_word(),
                applied_at_unix_ms: computed.records_observed_at_unix_ms(),
                valid_until_unix_ms: fresh_until_unix_ms,
                targets: landing_targets(computed, &[]),
                lapsed: Vec::new(),
            }),
            Some(TargetPolicyState::ActiveV2 {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms,
                mut targets,
                lapsed,
            }) => {
                for target in &mut targets {
                    let Some(need) = computed.pools().get(&target.resource) else {
                        continue;
                    };
                    let TargetCondition::AtLeast { amount } = target.condition;
                    stocks.insert(target.resource.clone(), amount);
                    // #455 MAKE fix round 1: on a pool whose need holds a made part, the part its
                    // holding covers alone ([`stored_part`]).
                    target.condition = TargetCondition::AtLeast {
                        amount: amount
                            .saturating_add(stored_part(*need).need)
                            .min(MAX_RESOURCE_TARGET_AMOUNT),
                    };
                }
                let landing = landing_targets(computed, &targets);
                targets.extend(landing);
                Some(TargetPolicyState::ActiveV2 {
                    policy_sha256,
                    applied_at_unix_ms,
                    valid_until_unix_ms: min_expiry(valid_until_unix_ms, fresh_until_unix_ms),
                    targets,
                    lapsed,
                })
            }
            Some(TargetPolicyState::ExpiredV2 {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms,
                targets,
            }) => Some(TargetPolicyState::ActiveV2 {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms: fresh_until_unix_ms,
                targets: landing_targets(computed, &[]),
                lapsed: targets
                    .into_iter()
                    .map(|target| LapsedTarget {
                        target,
                        valid_until_unix_ms,
                    })
                    .collect(),
            }),
            other => {
                not_stacked = matches!(
                    other,
                    Some(TargetPolicyState::Active { .. } | TargetPolicyState::Expired { .. })
                );
                other
            }
        };
        policy.needs = Some(Box::new(StackedNeeds {
            needs: computed.clone(),
            stocks,
            not_stacked,
        }));
    }
    policies
}

/// The targets of `computed`'s landing needs (each pool of an item without a recipe whose need
/// is above 0) that no target of `existing` names: `at_least` the need, the pool's own step and
/// importance, adjusting every producing candidate. #455 MAKE (register §1.558): and of each pool
/// of the kind [`PoolNeedKind::Making`] no target of `existing` names, `at_least` its need (the
/// holding and the made part), which [`resolve_v2`] lets cover the pool's makers alone. A pool of
/// the kind `Covered` or `Unsplit` gains none, as before.
fn landing_targets(
    computed: &InstanceRecordNeeds,
    existing: &[ResourceTargetSpecV2],
) -> Vec<ResourceTargetSpecV2> {
    computed
        .pools()
        .iter()
        .filter(|(resource, need)| {
            matches!(need.kind, PoolNeedKind::Lands | PoolNeedKind::Making { .. })
                && need.need > 0
                && !existing.iter().any(|target| target.resource == **resource)
        })
        .map(|(resource, need)| ResourceTargetSpecV2 {
            id: COMPUTED_TARGET_ID.to_owned(),
            resource: resource.clone(),
            condition: TargetCondition::AtLeast {
                amount: need.need.min(MAX_RESOURCE_TARGET_AMOUNT),
            },
            scale: None,
            importance_milli: None,
            rule: None,
            apply: TargetApplicationV2 {
                mode: TargetMode::Adjust,
                weight: TargetWeight::ScoreStage,
                manual_offset: None,
            },
            tasks: None,
        })
        .collect()
}

/// Reads every stored `session.resource_targets` record of `facts` as given, before the
/// time-validity projection, so a timeline reset never silently drops a policy. An
/// instance-scoped record that cannot be decoded, or that holds targets without an expiry, is
/// `Unreadable`; a withdrawal is no policy; `applied_at` is the record's `observed_at` and its
/// confidence is not read. A server- or game-scoped record is never a policy and never an
/// error: every instance it covers notes it as ignored (a server record over a game one). The
/// map holds only the instances with something to report. #455 SL2: every stored target as it is
/// stored, lines included, as the view (`ResourceTargetView`) shows them; the evaluation reads
/// [`weighed_policies_and_lines`].
pub(crate) fn instance_target_policies(
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> PolicyEvaluationResult<BTreeMap<String, InstanceTargetPolicy>> {
    Ok(target_policies(facts, time, |_, _| None)?.0)
}

/// #455 SL3 (register §1.559; `contracts/resource-targets.md`, "A pool's line";
/// `contracts/scheduling/README.md`, "A pool whose spending a line governs"): the lines in effect on
/// each instance, by the catalogue pool each is on: the `at_least` of every stored target the
/// evaluation's walk leaves out of what it weighs ([`weighed_policies_and_lines`]) that is live,
/// its record read whole as an active policy with the target among the targets it weighs (a v1 or
/// v2 document within its lifetime; a v3 target within its own lifetime, or without one). The
/// benefit gate presses the spenders of such a pool below its line; nothing else reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StoredSpendLines {
    /// The lines `L` by instance alias, then by catalogue pool id.
    by_instance: BTreeMap<String, BTreeMap<String, u64>>,
}

impl StoredSpendLines {
    /// The line `L` in effect on `instance_id` on the catalogue pool `pool_id`, if one is.
    pub(crate) fn line(&self, instance_id: &str, pool_id: &str) -> Option<u64> {
        self.by_instance.get(instance_id)?.get(pool_id).copied()
    }

    /// #455 RR4b-2 fix round 1 (register §1.562): every line in effect, by instance alias, then by
    /// catalogue pool id, which the evaluation hands out with the tasks it pressed
    /// (`EvaluatedNeeds::give_lines`).
    pub(crate) fn in_effect(&self) -> &BTreeMap<String, BTreeMap<String, u64>> {
        &self.by_instance
    }
}

/// #455 SL2 (register §1.547; `contracts/resource-targets.md`, "A pool's line"): the stored
/// policies as the evaluation weighs them, [`instance_target_policies`] with each record read
/// without its lines: a stored target whose pool, as [`target_pool`] gives it for the record's
/// instance in `catalog`, writes `spend_line` ([`line_pool`]) is left out of the record's targets,
/// its own lifetime with it, before anything reads them, so a line adds no term, order, reason,
/// gap, run count or stacked need to any task, and a record that holds lines alone is read as one
/// that holds no target (no policy). Nothing stored is rewritten; the view and the goal page show
/// the lines as stored. #455 SL3 (register §1.559): the walk is a partition, and its other half,
/// the lines in effect read from the same records ([`StoredSpendLines`]), is handed to the benefit
/// gate beside the policies.
pub(crate) fn weighed_policies_and_lines(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> PolicyEvaluationResult<(BTreeMap<String, InstanceTargetPolicy>, StoredSpendLines)> {
    target_policies(facts, time, |instance_id, resource| {
        facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == instance_id)
            .and_then(|instance| line_pool_of(catalog, resource, instance))
            .map(|pool| pool.id.as_str())
    })
}

/// #455 SL2's reading of the stored policies as the evaluation weighs them: the first half of
/// [`weighed_policies_and_lines`], which SL2's gate compares with the view's reading.
#[cfg(test)]
pub(crate) fn weighed_target_policies(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> PolicyEvaluationResult<BTreeMap<String, InstanceTargetPolicy>> {
    Ok(weighed_policies_and_lines(catalog, facts, time)?.0)
}

/// The walk of [`instance_target_policies`] and [`weighed_policies_and_lines`]: each record read by
/// [`stored_policy_state`] without the targets `line` names a pool of, by the record's instance and
/// the target's `resource`. #455 SL3 (register §1.559): and the partition's other half, each
/// instance-scoped record read whole by the same reader, whose live targets `line` names a pool of
/// are the instance's lines in effect on those pools ([`StoredSpendLines`]).
fn target_policies<'a>(
    facts: &EvaluationFacts,
    time: EvaluationTime,
    line: impl Fn(&str, &str) -> Option<&'a str>,
) -> PolicyEvaluationResult<(BTreeMap<String, InstanceTargetPolicy>, StoredSpendLines)> {
    let mut policies = BTreeMap::<String, InstanceTargetPolicy>::new();
    let mut lines = StoredSpendLines::default();
    for fact in facts
        .facts
        .iter()
        .filter(|fact| fact.fact_key == RESOURCE_TARGETS_FACT_KEY)
    {
        let scope_kind = match &fact.scope {
            ScopeSelector::Instance { instance_id } => {
                let of_instance = |resource: &str| line(instance_id.as_str(), resource).is_some();
                if let Some(state) = stored_policy_state(fact, instance_id, time, &of_instance) {
                    policies.entry(instance_id.clone()).or_default().state = Some(state);
                }
                // #455 SL3: the targets the read above left out that the record, read whole,
                // weighs now (it is active and they are live) are the lines in effect.
                let whole = stored_policy_state(fact, instance_id, time, &|_: &str| false);
                let live = match &whole {
                    Some(TargetPolicyState::Active { targets, .. }) => targets
                        .iter()
                        .map(|target| (target.resource.as_str(), target.condition))
                        .collect::<Vec<_>>(),
                    Some(TargetPolicyState::ActiveV2 { targets, .. }) => targets
                        .iter()
                        .map(|target| (target.resource.as_str(), target.condition))
                        .collect(),
                    _ => Vec::new(),
                };
                for (resource, condition) in live {
                    if let Some(pool_id) = line(instance_id.as_str(), resource) {
                        let TargetCondition::AtLeast { amount } = condition;
                        lines
                            .by_instance
                            .entry(instance_id.clone())
                            .or_default()
                            .insert(pool_id.to_owned(), amount);
                    }
                }
                continue;
            }
            ScopeSelector::Server { .. } => "server",
            ScopeSelector::Game { .. } => "game",
        };
        for instance in facts
            .instances
            .iter()
            .filter(|instance| scope_matches_instance(&fact.scope, instance))
        {
            let entry = policies.entry(instance.instance_id.clone()).or_default();
            if entry.ignored.is_none() || scope_kind == "server" {
                entry.ignored = Some((scope_kind, fact.observed_at_unix_ms));
            }
        }
    }
    Ok((policies, lines))
}

/// Workflow #455 G-R2a (the coordinator's ruling of 11-14 on #1702): whether `ResourceTargetView`
/// answers no `active` for `instance_id`'s stored record of `rows`, observed at
/// `observed_at_unix_ms` with the expiry `expires_at_unix_ms`. It is the read's own judgement: the
/// view answers `active` exactly for a record [`stored_policy_state`] reads as a policy (active or
/// expired, which `now_unix_ms` only tells apart), none for a record it reads as no policy (a
/// withdrawal, or a v3 record of entries alone), and refuses a record it cannot read, which is not
/// judged so here. The fact write gate compares `ApplyResourceTargets.expected_version` with `0`
/// for a record without `active`, the version the read answers, and with its sequence otherwise.
pub fn resource_targets_without_active(
    rows: &[BTreeMap<String, ContractFactScalar>],
    observed_at_unix_ms: u64,
    expires_at_unix_ms: Option<u64>,
    instance_id: &str,
    now_unix_ms: u64,
) -> bool {
    let fact = ObservedFact {
        scope: ScopeSelector::Instance {
            instance_id: instance_id.to_owned(),
        },
        fact_key: RESOURCE_TARGETS_FACT_KEY.to_owned(),
        value: FactValue::RecordList(v3::policy_rows(rows)),
        observed_at_unix_ms,
        expires_at_unix_ms,
        confidence_milli: 1_000,
    };
    let time = EvaluationTime {
        unix_ms: now_unix_ms,
        monotonic_ms: 0,
    };
    stored_policy_state(&fact, instance_id, time, &|_: &str| false).is_none()
}

/// One instance-scoped record as a policy, each version by its reader. #455 SL2: without the
/// targets `line` names by their `resource` (after the record's own checks, so a record they would
/// leave unreadable stays so); a record left with none reads as no policy.
fn stored_policy_state(
    fact: &ObservedFact,
    instance_id: &str,
    time: EvaluationTime,
    line: &dyn Fn(&str) -> bool,
) -> Option<TargetPolicyState> {
    let unreadable = |code| Some(TargetPolicyState::Unreadable { code });
    let FactValue::RecordList(rows) = &fact.value else {
        return unreadable(RowsDecodeError::MalformedRows.code());
    };
    // Workflow #455 G-R2a: a v3 header selects the v3 reader, which reads the targets as v2's.
    if v3::declares_v3_rows(rows) {
        return v3::stored_policy_state_v3(fact, rows, instance_id, time, line);
    }
    if declares_v2_rows(rows) {
        return stored_policy_state_v2(fact, rows, instance_id, time, line);
    }
    let decoded = match decode_rows(rows, instance_id) {
        Ok(decoded) => decoded,
        Err(error) => return unreadable(error.code()),
    };
    if decoded.targets.is_empty() {
        return None;
    }
    let Some(valid_until_unix_ms) = fact.expires_at_unix_ms else {
        return unreadable(RowsDecodeError::MalformedRows.code());
    };
    let DecodedResourceTargets {
        policy_sha256,
        mut targets,
    } = decoded;
    targets.retain(|target| !line(target.resource.as_str()));
    if targets.is_empty() {
        return None;
    }
    let applied_at_unix_ms = fact.observed_at_unix_ms;
    Some(if time.unix_ms > valid_until_unix_ms {
        TargetPolicyState::Expired {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms,
            targets,
        }
    } else {
        TargetPolicyState::Active {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms,
            targets,
        }
    })
}

/// [`stored_policy_state`] for a v2 record: unreadable when its rows are refused or it holds
/// targets without an expiry, no policy for a withdrawal, else active or expired. #455 SL2: without
/// the targets `line` names; a record left with none is no policy.
fn stored_policy_state_v2(
    fact: &ObservedFact,
    rows: &[BTreeMap<String, FactScalar>],
    instance_id: &str,
    time: EvaluationTime,
    line: &dyn Fn(&str) -> bool,
) -> Option<TargetPolicyState> {
    let unreadable = |code| Some(TargetPolicyState::Unreadable { code });
    let DecodedResourceTargetsV2 {
        policy_sha256,
        mut targets,
    } = match decode_rows_v2(rows, instance_id) {
        Ok(decoded) => decoded,
        Err(error) => return unreadable(error.code()),
    };
    if targets.is_empty() {
        return None;
    }
    let Some(valid_until_unix_ms) = fact.expires_at_unix_ms else {
        return unreadable(RowsDecodeError::MalformedRows.code());
    };
    targets.retain(|target| !line(target.resource.as_str()));
    if targets.is_empty() {
        return None;
    }
    let applied_at_unix_ms = fact.observed_at_unix_ms;
    Some(if time.unix_ms > valid_until_unix_ms {
        TargetPolicyState::ExpiredV2 {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms,
            targets,
        }
    } else {
        TargetPolicyState::ActiveV2 {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms: Some(valid_until_unix_ms),
            targets,
            lapsed: Vec::new(),
        }
    })
}

/// Every pool of `catalog` judged for `instance` with the predicates of a v2 target that names
/// no tasks (Workflow #338 R5): a pool that does not resolve, is not observable or is out of the
/// instance's scope ([`resolve_target_pool`]), or that no task of the instance produces, is not
/// targetable with that reason; every other pool is, with its producing tasks, the defaults its
/// valuation supplies, else (#455 B3-P) its `target_defaults` (as [`target_terms`] reads them,
/// [`pool_target_terms`]), and its inventory as the time-validity projection of `facts` shows it
/// ([`observe_target`]). #503 GOAL-1: each pool once, named as the game root's files write it
/// (a composed copy without `@<alias>`), the name a target takes. #455 SL2 (register §1.547): a
/// pool that writes `spend_line` takes a line, which needs no producer: it is targetable whatever
/// its producing tasks, its defaults its `spend_line`'s `scale` and `price_milli`
/// ([`listed_terms`]), so neither is required. Pure.
pub fn targetable_resources(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    instance: &InstanceSnapshot,
    time: EvaluationTime,
) -> Result<(Vec<TargetableResource>, Vec<NotTargetableResource>), ResourceTargetsError> {
    targetable_resources_with_readings(
        catalog,
        facts,
        &GivenPoolReadings::default(),
        instance,
        time,
    )
}

/// #455 P2 (register §1.505, ruling 7): [`targetable_resources`] with the readings the host gave
/// the pools read from rows of a list (`readings`): such a pool is targetable, its observation
/// the reading ([`observe_target`]).
pub fn targetable_resources_with_readings(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    readings: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    time: EvaluationTime,
) -> Result<(Vec<TargetableResource>, Vec<NotTargetableResource>), ResourceTargetsError> {
    let projected =
        project_time_validity(catalog, facts, time).map_err(ResourceTargetsError::Evaluation)?;
    let given = project_given_validity(catalog, readings, &facts.instances, time)
        .map_err(ResourceTargetsError::Evaluation)?;
    let mut targetable = Vec::new();
    let mut not_targetable = Vec::new();
    // #503 GOAL-1 (rulings 1 and 2): each pool is named once, as the game root's files write it,
    // the name a target takes, and judged as a target of that name is ([`target_pool`]): another
    // instance's copy of a pool this instance has is no second pool of the instance, and the copies
    // of a pool of other instances are one name. With no copy in the catalog every name is a pool's
    // id, each once, as before.
    let mut named = BTreeSet::new();
    for declared in &catalog.catalog().pools.pools {
        let resource = file_pool_id(&declared.id);
        if !named.insert(resource) {
            continue;
        }
        let (pool, fact_key) = match resolve_target_pool(catalog, resource, instance) {
            Ok(resolved) => resolved,
            Err((reason, _)) => {
                not_targetable.push(NotTargetableResource {
                    resource: resource.to_owned(),
                    reason,
                });
                continue;
            }
        };
        let producing_tasks = catalog
            .catalog()
            .tasks
            .tasks
            .iter()
            .filter(|task| {
                task_on_instance(task, instance).is_ok() && per_run_production(task, &pool.id) >= 1
            })
            .map(|task| task.id.clone())
            .collect::<Vec<_>>();
        // #455 SL2 (register §1.547): a line needs no producer.
        if producing_tasks.is_empty() && !line_pool(pool) {
            not_targetable.push(NotTargetableResource {
                resource: resource.to_owned(),
                reason: ResourceTargetsRejectionReason::UnmappedTask,
            });
            continue;
        }
        // #455 B3-P (register §1.522): the pool's valuation's, else its `target_defaults`. #455
        // SL2: a line's pool its `spend_line`'s, so neither term is required.
        let (default_scale, default_importance_milli) = listed_terms(pool);
        let observation = match observe_target(&projected, &given, instance, pool, &fact_key, time)
        {
            TargetObservation::Known {
                current,
                observed_at_unix_ms,
                ..
            } => ResourceTargetObservation {
                current: Some(current),
                observed_at_unix_ms: Some(observed_at_unix_ms),
                pending: None,
            },
            TargetObservation::Pending { reason } => ResourceTargetObservation {
                current: None,
                observed_at_unix_ms: None,
                pending: Some(reason),
            },
        };
        targetable.push(TargetableResource {
            resource: resource.to_owned(),
            fact_key,
            producing_tasks,
            default_scale,
            default_importance_milli,
            scale_required: default_scale.is_none(),
            importance_required: default_importance_milli.is_none(),
            observation,
        });
    }
    Ok((targetable, not_targetable))
}

/// POOL-VIEW (`runtime-client` 23; `contracts/runtime-interface.md`, "The pools of an
/// application"): one row for each pool of `catalog` that `instance` uses, in the catalog's order:
/// each pool named once, as the game root's files write it (a composed copy without `@<alias>`),
/// and resolved for the instance as a target of that name is ([`target_pool`]); a pool whose scope
/// does not cover the instance is not one it uses and has no row. Each row is read at `time` from
/// `facts` and `readings` (the pools read from rows of a list), as the targetable list reads a
/// pool: the reading as [`observe_target`] gives it (a `ledger_fact` pool's projected by its
/// regeneration rule up to its capacity, a reading above its capacity as read, any other as
/// observed; a pool observed through a task's outcome reads none, `not_observable`), but for a pool
/// that does not regenerate whose capacity fact gives no capacity ([`observe_pool_view`]), with its
/// source and its fact key; the capacity as the evaluator reads it ([`pool_bound`]: the catalog's
/// number, or the one its capacity fact gives, else why it gives none); the regeneration rule of a
/// pool that regenerates; and the valuation's `name` and `unit`, copied. No line is computed and
/// no name is made: the names a `goal-tables.json` gives are the host's to copy. Workflow #522
/// BOOK-B5-1: a row is its key's record whatever books `readings` holds, and its `book` is absent:
/// what a book says is [`pool_view_books`]' and the host's to put beside it. Pure.
pub fn pool_view_rows(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    readings: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    time: EvaluationTime,
) -> PolicyEvaluationResult<Vec<PoolViewRow>> {
    let projected = project_time_validity(catalog, facts, time)?;
    let mut given = project_given_validity(catalog, readings, &facts.instances, time)?;
    given.give_books(GivenBooks::default());
    Ok(viewed_pools(catalog, instance)
        .into_iter()
        .map(|(pool_id, pool)| pool_view_row(&projected, &given, instance, pool, pool_id, time))
        .collect())
}

/// POOL-VIEW: the pools of `catalog` that `instance` uses, in the catalog's order, each once and
/// beside the name the game root's files write ([`pool_view_rows`]).
fn viewed_pools<'c>(
    catalog: &'c CompiledCatalog,
    instance: &InstanceSnapshot,
) -> Vec<(&'c str, &'c PoolSpec)> {
    let mut named = BTreeSet::new();
    catalog
        .catalog()
        .pools
        .pools
        .iter()
        .map(|declared| file_pool_id(&declared.id))
        .filter(|pool_id| named.insert(*pool_id))
        .filter_map(|pool_id| {
            target_pool(catalog, pool_id, instance)
                .filter(|pool| scope_matches_instance(&pool.scope, instance))
                .map(|pool| (pool_id, pool))
        })
        .collect()
}

/// Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5): what an evaluation at the
/// time of a view reads of a pool's key because of the instance's resource book
/// ([`pool_view_books`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolBooked {
    /// The key's row is in force: the booked amount, projected from `as_of_unix_ms` by the pool's
    /// regeneration rule, and whether it holds a gain no reading showed
    /// ([`GivenBookState::holds_unconfirmed_gain`]).
    InForce {
        current: i64,
        unconfirmed_gain: bool,
        as_of_unix_ms: u64,
    },
    /// The key's row stopped, or its amount is past the constant capacity of a pool read from the key
    /// ([`GivenBooks::project`]): what the key holds is not known.
    Stopped { as_of_unix_ms: u64 },
}

/// Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5, B;
/// `contracts/runtime-interface.md`, "The pools of an application"): for each pool of
/// [`pool_view_rows`]' rows whose key an evaluation of `facts` and `readings` at `time` reads
/// otherwise because of the resource books `readings` holds, what it reads, by the pool's name in the
/// rows. The evaluator's own functions give it: the books as the timeline's resets and the pools'
/// capacities leave them ([`project_given_validity`]), the row of the very record the pool's row
/// reads ([`GivenBooks::on`]), and its amount as a target's inventory reads it
/// ([`observe_pool_view`]). A pool whose row has no reading (missing, expired, reset, below its
/// confidence, no amount) has none here: a book never outlives the record it rests on. Pure.
pub fn pool_view_books(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    readings: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    time: EvaluationTime,
) -> PolicyEvaluationResult<BTreeMap<String, PoolBooked>> {
    if readings.books().is_empty() {
        return Ok(BTreeMap::new());
    }
    let projected = project_time_validity(catalog, facts, time)?;
    let given = project_given_validity(catalog, readings, &facts.instances, time)?;
    Ok(viewed_pools(catalog, instance)
        .into_iter()
        .filter_map(|(pool_id, pool)| {
            pool_booked(&projected, &given, instance, pool, time)
                .map(|booked| (pool_id.to_owned(), booked))
        })
        .collect())
}

/// What the book of `pool`'s key says beside its reading at `time` ([`pool_view_books`]). The state is
/// asked before the amount: of a row that stopped [`observe_target`] reads the record, which is no
/// booked amount.
fn pool_booked(
    projected: &EvaluationFacts,
    given: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    pool: &PoolSpec,
    time: EvaluationTime,
) -> Option<PoolBooked> {
    let ObservationRef::Fact { fact_key } = &pool.observation else {
        return None;
    };
    let state = given
        .books()
        .on(target_fact(projected, instance, fact_key)?)?;
    let TargetObservation::Known {
        current, booked, ..
    } = observe_pool_view(projected, given, instance, pool, fact_key, time)
    else {
        return None;
    };
    match state {
        GivenBookState::InForce { as_of_unix_ms, .. } => booked.then_some(PoolBooked::InForce {
            current,
            unconfirmed_gain: state.holds_unconfirmed_gain(),
            as_of_unix_ms,
        }),
        GivenBookState::Stopped { as_of_unix_ms } => Some(PoolBooked::Stopped { as_of_unix_ms }),
    }
}

/// POOL-VIEW: the row of `pool`, named `pool_id`, read at `time` ([`pool_view_rows`]).
fn pool_view_row(
    projected: &EvaluationFacts,
    given: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    pool: &PoolSpec,
    pool_id: &str,
    time: EvaluationTime,
) -> PoolViewRow {
    let (source, fact_key) = match &pool.observation {
        ObservationRef::Fact { fact_key } => (PoolReadingSource::Fact, Some(fact_key.clone())),
        ObservationRef::ListRows { fact_key, .. } => {
            (PoolReadingSource::ListRows, Some(fact_key.clone()))
        }
        ObservationRef::Outcome { .. } => (PoolReadingSource::Outcome, None),
    };
    let (current, observed_at_unix_ms, fresh_until_unix_ms, pending) = match fact_key.as_deref() {
        None => (None, None, None, Some(PoolReadingPending::NotObservable)),
        Some(fact_key) => match observe_pool_view(projected, given, instance, pool, fact_key, time)
        {
            TargetObservation::Known {
                current,
                observed_at_unix_ms,
                fresh_until_unix_ms,
                ..
            } => (
                Some(current),
                Some(observed_at_unix_ms),
                fresh_until_unix_ms,
                None,
            ),
            TargetObservation::Pending { reason } => {
                (None, None, None, Some(PoolReadingPending::from(reason)))
            }
        },
    };
    let regenerating = match &pool.projection {
        PoolProjection::Regenerating(projection) => Some(PoolViewRegeneration {
            amount: projection.amount,
            per_ms: projection.per_ms,
        }),
        PoolProjection::NonRegenerating { .. } => None,
    };
    let valuation = pool.declared_valuation();
    PoolViewRow {
        pool: pool_id.to_owned(),
        source,
        fact_key,
        current,
        observed_at_unix_ms,
        fresh_until_unix_ms,
        pending,
        capacity: pool_view_capacity(pool, projected, time),
        regenerating,
        valuation_name: valuation.map(|valuation| valuation.name.clone()),
        valuation_unit: valuation.map(|valuation| valuation.unit.clone()),
        names: None,
        book: None,
    }
}

/// POOL-VIEW fix round 1 (the coordinator's choice on the review's M1): the reading of `pool` the
/// view gives, read under `fact_key` at `time`. [`observe_target`]'s, but for one case: a pool that
/// does not regenerate reads as observed whatever its capacity ([`project_pool_value`] gives such a
/// reading back as it is), so when its capacity fact gives no capacity ([`pool_bound`]) and
/// [`observe_target`] leaves it pending, its reading is [`observe_target`]'s of the same pool held
/// to a capacity every reading is within (the largest constant): the same checks of the reading
/// (present, confident enough, not expired, an integer), the freshness of the reading alone, and
/// nothing of the capacity, which the row's own `capacity` says. A pool that regenerates reads as
/// [`observe_target`] gives it: a `ledger_fact` one cannot be projected without its capacity and
/// is pending with the capacity fact's word. Nothing [`observe_target`] or what it calls does is
/// changed.
fn observe_pool_view(
    projected: &EvaluationFacts,
    given: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    pool: &PoolSpec,
    fact_key: &str,
    time: EvaluationTime,
) -> TargetObservation {
    let observed = observe_target(projected, given, instance, pool, fact_key, time);
    let capacity_unread = matches!(pool.projection, PoolProjection::NonRegenerating { .. })
        && matches!(observed, TargetObservation::Pending { .. })
        && pool_bound(pool, projected, time).is_err();
    if !capacity_unread {
        return observed;
    }
    let unbounded = PoolSpec {
        capacity: PoolCapacity::Constant(u64::MAX),
        ..pool.clone()
    };
    observe_target(projected, given, instance, &unbounded, fact_key, time)
}

/// POOL-VIEW: the capacity of `pool` at `time` in `facts`, as the evaluator holds the pool to it
/// ([`pool_bound`]): a number the catalog writes is itself; one read from a fact names its fact
/// and gives its number, or why it gives none (`missing`, `low_confidence`, `expired`, or
/// `invalid_value` for no integer or no positive capacity).
fn pool_view_capacity(
    pool: &PoolSpec,
    facts: &EvaluationFacts,
    time: EvaluationTime,
) -> PoolViewCapacity {
    let fact_key = match &pool.capacity {
        PoolCapacity::Constant(capacity) => {
            return PoolViewCapacity {
                source: PoolCapacitySource::Constant,
                fact_key: None,
                value: Some(*capacity),
                pending: None,
            };
        }
        PoolCapacity::Fact(reference) => reference.fact_key.clone(),
    };
    let (value, pending) = match pool_bound(pool, facts, time) {
        Ok(bound) => (Some(bound.capacity()), None),
        Err(reason) => (None, Some(PoolReadingPending::from(pending_reason(reason)))),
    };
    PoolViewCapacity {
        source: PoolCapacitySource::Fact,
        fact_key: Some(fact_key),
        value,
        pending,
    }
}

/// One instance's stored resource target policy as the evaluator reads it (Workflow #338 R5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredResourceTargets {
    /// No instance-scoped policy, or a withdrawal (`targets: []`).
    None,
    /// The stored record cannot be read; `code` is the evaluator's degradation code.
    Unreadable {
        code: Code,
    },
    Policy(Box<StoredResourceTargetPolicy>),
}

/// A readable stored policy: its identity and lifetime, its targets in document form and, per
/// target whose pool still resolves for the instance, what it observes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredResourceTargetPolicy {
    pub policy_sha256: String,
    pub schema_version: &'static str,
    pub applied_at_unix_ms: u64,
    /// A v1 or v2 policy's lifetime; absent for a v3 record, whose targets carry their own
    /// (Workflow #455 G-R2a).
    pub valid_until_unix_ms: Option<u64>,
    /// A v1 or v2 policy past its lifetime; a v3 record every target of which is past its own.
    pub expired: bool,
    pub targets: Vec<serde_json::Value>,
    pub conditions: Vec<ResourceTargetCondition>,
}

/// One stored target as the view reads it: its document form, id, pool and `at_least` amount.
type StoredTarget = (serde_json::Value, String, String, u64);

/// Reads `instance`'s stored policy through [`instance_target_policies`] (the decoders and the
/// active or expired state the evaluator uses), then, with an active `catalog`, the condition of
/// every target whose pool still resolves, as `ApplyResourceTargets` reports it. Pure. #455 P2:
/// a target on a pool read from rows of a list is computed from the reading the host gave it
/// (`readings`).
pub fn active_resource_targets(
    catalog: Option<&CompiledCatalog>,
    facts: &EvaluationFacts,
    readings: &GivenPoolReadings,
    instance: &InstanceSnapshot,
    time: EvaluationTime,
) -> Result<StoredResourceTargets, ResourceTargetsError> {
    fn stored<T: Serialize>(
        target: &T,
        id: &str,
        resource: &str,
        condition: TargetCondition,
    ) -> Result<StoredTarget, ResourceTargetsError> {
        let TargetCondition::AtLeast { amount } = condition;
        let document = serde_json::to_value(target).map_err(|_| {
            ResourceTargetsError::Internal(PolicyCode::ResourceTargetsViewEncodeFailed.code())
        })?;
        Ok((document, id.to_owned(), resource.to_owned(), amount))
    }
    let state = instance_target_policies(facts, time)
        .map_err(ResourceTargetsError::Evaluation)?
        .remove(&instance.instance_id)
        .and_then(|policy| policy.state);
    let v1_targets = |targets: &[ResourceTargetSpec]| {
        targets
            .iter()
            .map(|target| stored(target, &target.id, &target.resource, target.condition))
            .collect::<Result<Vec<_>, _>>()
    };
    let v2_targets = |targets: &[ResourceTargetSpecV2]| {
        targets
            .iter()
            .map(|target| stored(target, &target.id, &target.resource, target.condition))
            .collect::<Result<Vec<_>, _>>()
    };
    // Workflow #455 G-R2a: a v3 record reads as a v2 policy; the view shows its own document,
    // every target with its own lifetime, and no lifetime of the record.
    let v3_targets = || {
        v3::stored_v3_targets(facts, &instance.instance_id)
            .map(|targets| {
                targets
                    .iter()
                    .map(|target| stored(target, &target.id, &target.resource, target.condition))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()
    };
    let (policy_sha256, schema_version, applied_at_unix_ms, valid_until_unix_ms, expired, targets) =
        match state {
            None => return Ok(StoredResourceTargets::None),
            Some(TargetPolicyState::Unreadable { code }) => {
                return Ok(StoredResourceTargets::Unreadable { code });
            }
            Some(TargetPolicyState::Active {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms,
                targets,
            }) => (
                policy_sha256,
                RESOURCE_TARGETS_SCHEMA_VERSION,
                applied_at_unix_ms,
                Some(valid_until_unix_ms),
                false,
                v1_targets(&targets)?,
            ),
            Some(TargetPolicyState::Expired {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms,
                targets,
            }) => (
                policy_sha256,
                RESOURCE_TARGETS_SCHEMA_VERSION,
                applied_at_unix_ms,
                Some(valid_until_unix_ms),
                true,
                v1_targets(&targets)?,
            ),
            Some(TargetPolicyState::ActiveV2 {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms,
                targets,
                ..
            }) => match v3_targets()? {
                Some(targets) => (
                    policy_sha256,
                    RESOURCE_TARGETS_SCHEMA_VERSION_V3,
                    applied_at_unix_ms,
                    None,
                    false,
                    targets,
                ),
                None => (
                    policy_sha256,
                    RESOURCE_TARGETS_SCHEMA_VERSION_V2,
                    applied_at_unix_ms,
                    valid_until_unix_ms,
                    false,
                    v2_targets(&targets)?,
                ),
            },
            Some(TargetPolicyState::ExpiredV2 {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms,
                targets,
            }) => match v3_targets()? {
                Some(targets) => (
                    policy_sha256,
                    RESOURCE_TARGETS_SCHEMA_VERSION_V3,
                    applied_at_unix_ms,
                    None,
                    true,
                    targets,
                ),
                None => (
                    policy_sha256,
                    RESOURCE_TARGETS_SCHEMA_VERSION_V2,
                    applied_at_unix_ms,
                    Some(valid_until_unix_ms),
                    true,
                    v2_targets(&targets)?,
                ),
            },
        };
    let mut conditions = Vec::new();
    if let Some(catalog) = catalog {
        let projected = project_time_validity(catalog, facts, time)
            .map_err(ResourceTargetsError::Evaluation)?;
        let given = project_given_validity(catalog, readings, &facts.instances, time)
            .map_err(ResourceTargetsError::Evaluation)?;
        for (_, target_id, resource, amount) in &targets {
            let Ok((pool, fact_key)) = resolve_target_pool(catalog, resource, instance) else {
                continue;
            };
            let state = match observe_target(&projected, &given, instance, pool, &fact_key, time) {
                TargetObservation::Known {
                    current,
                    observed_at_unix_ms,
                    ..
                } => ResourceTargetConditionState::Computed {
                    current,
                    observed_at_unix_ms,
                    gap: amount.saturating_sub(current.unsigned_abs()),
                },
                TargetObservation::Pending { reason } => {
                    ResourceTargetConditionState::AwaitingObservation { reason }
                }
            };
            conditions.push(ResourceTargetCondition {
                target_id: target_id.clone(),
                // #503 GOAL-1 (fix round 1): the stored target's own name of its pool, the file's
                // id, as the view's `targets` and its targetable lists name it.
                resource: resource.clone(),
                fact_key,
                state,
            });
        }
    }
    Ok(StoredResourceTargets::Policy(Box::new(
        StoredResourceTargetPolicy {
            policy_sha256,
            schema_version,
            applied_at_unix_ms,
            valid_until_unix_ms,
            expired,
            targets: targets.into_iter().map(|(document, ..)| document).collect(),
            conditions,
        },
    )))
}

/// What a stored policy does to one score-stage candidate (Workflow #308 RT-S1b).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TargetEffect {
    /// The instance has no policy, or no target of it names the task.
    None,
    /// The instance's stored policy cannot be read; every candidate of the instance.
    PolicyUnreadable {
        code: Code,
    },
    /// The instance's policy has expired; only the candidates it names.
    PolicyExpired {
        policy_sha256: String,
        applied_at_unix_ms: u64,
        valid_until_unix_ms: u64,
    },
    /// The target's pool, or this task, no longer maps in the active catalog.
    Unmapped {
        id: String,
        resource: String,
        task: String,
        why: &'static str,
    },
    /// The inventory has no usable observation (time-validity projected facts).
    Pending {
        id: String,
        fact_key: String,
        reason: ResourceTargetPendingReason,
    },
    /// The gap is zero: the target has no effect and an override is released.
    Satisfied {
        id: String,
        policy_sha256: String,
        applied_at_unix_ms: u64,
        current: i64,
        at_least: u64,
        mode: TargetMode,
        /// SS-6: the target's pool, whose gap a dispatch of the task hands its run as 0.
        resource: String,
        /// Workflow #522 BOOK-B5-2: whether `current` is the pool's key's booked value.
        held_by_book: bool,
    },
    Applied(Box<AppliedTarget>),
    /// What an active v2 policy adds to the candidate (Workflow #335 S2b); every candidate of
    /// the instance meets one, with a zero term when nothing of it is weighed.
    Resources(Box<ResourceTerm>),
}

/// The resource term `R` of one candidate, with everything its reasons show: under an active v2
/// policy the base weights plus its targets' shortfall weights; on every other instance the base
/// weights alone (SS-1, Alice's ruling 100: the base valuation always counts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResourceTerm {
    /// `R = min(Σ T, 1_000_000)`, added to the effective score.
    pub(crate) term_milli: u64,
    capped: bool,
    /// The effective override covering the candidate: its target id and offset switch.
    pub(crate) override_target: Option<(String, ManualOffset)>,
    /// The policy lifetime and the expiry of every inventory observation behind an applied
    /// target that weighs the candidate: they bound its freshness when it takes part. A base
    /// term alone has neither: the valuation is a catalog declaration.
    pub(crate) valid_until_unix_ms: Option<u64>,
    pub(crate) inventory_expiries: Vec<u64>,
    /// The active v2 policy `(policy_sha256, applied_at)`; `None` for the base weights alone.
    policy: Option<(String, u64)>,
    /// One `resource_targets` item per target covering the candidate, in document order.
    targets: Vec<String>,
    /// `(target, resource, task, why)` when a target names the task but the task, or the
    /// target's resource, no longer maps.
    unmapped: Option<(String, String, String, &'static str)>,
    /// One item per weighed resource, by term descending, then pool id.
    items: Vec<WeightItem>,
    /// Workflow #455 G-R2a: the own lifetime of the first lapsed v3 target that covered the
    /// candidate, which then says what an expired v2 policy says; `None` under a v2 record.
    lapsed_until_unix_ms: Option<u64>,
    /// Workflow #455 RR3: one `goal_records_need` for each target covering the candidate whose
    /// pool has a need computed from the instance's stored records, in target order.
    needs: Vec<DecisionReason>,
}

/// SS-2b: one pool of a candidate's resource term as its net benefit reads it
/// ([`ResourceTerm::pool_weights`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PoolWeight {
    /// `W = B + Γ`, the pool's effective weight for the candidate: a unit consumed costs it, and a
    /// unit produced is worth it to a task without a fixed value. #503 FIXV (register §1.550): it
    /// holds the pool's own `B` also for a task with a fixed value, whose term counts `Γ` alone.
    pub(crate) weight_milli: u64,
    /// #503 FIXV (register §1.550): `Γ`, the part of `W` a goal in force that covers the candidate
    /// adds (0 without one): all a task with a fixed value reads of a pool it produces, so a priced
    /// product's base valuation `B` is never added to the fixed value. Equal to `W` for a pool
    /// without a valuation.
    pub(crate) gap_weight_milli: u64,
    /// `Q`, the step its term divides by: the pool's `valuation.scale`, else the `scale` of the
    /// goal that covers the candidate (#455 B1, register §1.518: the step of a fixed-value task's
    /// goal term), its own, else (#455 B3-P, register §1.522) the pool's `target_defaults.scale`.
    pub(crate) step: u64,
}

/// One weighed resource of a candidate: `T = ⌊r · W / Q⌋` with `W = B + Γ`; #503 FIXV (register
/// §1.550): for a task with a fixed value `B` is 0 here, so `T = ⌊r · Γ / Q⌋`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WeightItem {
    pool: String,
    per_run: u128,
    step: u64,
    base_milli: u64,
    gap_weight_milli: u64,
    effective_milli: u64,
    /// #503 FIXV: `B_p + Γ` with the pool's own base valuation whatever the task declares, the
    /// weight [`ResourceTerm::pool_weights`] hands the net benefit, which a consumption of the pool
    /// costs; `effective_milli` for a task without a fixed value.
    weight_milli: u64,
    term_milli: u128,
}

impl ResourceTerm {
    /// Whether the policy moves the candidate: a positive term or an effective override.
    pub(crate) fn takes_part(&self) -> bool {
        self.term_milli > 0 || self.override_target.is_some()
    }

    /// SS-2b: the effective weight `W = B + Γ` of each pool this term weighs, with the step `Q` its
    /// term divides by, by pool id; the net benefit reads the resource layer's own weights and
    /// writes none. #503 FIXV (register §1.550): with its gap weight `Γ` beside it; `W` holds the
    /// pool's own `B` also where the term counted it 0 (a task with a fixed value).
    pub(crate) fn pool_weights(&self) -> BTreeMap<String, PoolWeight> {
        self.items
            .iter()
            .map(|item| {
                (
                    item.pool.clone(),
                    PoolWeight {
                        weight_milli: item.weight_milli,
                        gap_weight_milli: item.gap_weight_milli,
                        step: item.step,
                    },
                )
            })
            .collect()
    }

    /// The candidate's v2 reasons after the policy-level one, in this order and each at most
    /// once: `resource_targets`, `resource_target_unmapped`, `resource_target_override` (each
    /// with its `resource_target_id`), `resource_weights`.
    pub(crate) fn reasons(
        &self,
        score_milli: Option<i64>,
        offset_milli: i64,
    ) -> Vec<DecisionReason> {
        let mut reasons = Vec::with_capacity(4);
        if !self.targets.is_empty() {
            reasons.push(DecisionReason {
                outcome: Outcome::new(PolicyCode::ResourceTargets),
                detail: bounded_list(String::new(), &self.targets, "; "),
            });
        }
        if let Some((id, resource, task, why)) = &self.unmapped {
            reasons.push(DecisionReason {
                outcome: Outcome::new(PolicyCode::ResourceTargetUnmapped)
                    .resource_target_id(id.as_str()),
                detail: format!("resource={resource} task={task} why={why}"),
            });
        }
        if let Some((id, manual_offset)) = &self.override_target {
            let score = score_milli.map_or_else(|| "none".to_owned(), |score| score.to_string());
            reasons.push(DecisionReason {
                outcome: Outcome::new(PolicyCode::ResourceTargetOverride)
                    .resource_target_id(id.as_str()),
                detail: match manual_offset {
                    ManualOffset::Keep => format!(
                        "superseded score={score}; offset={offset_milli} kept (manual_offset=keep); utility kept"
                    ),
                    ManualOffset::Supersede => format!(
                        "superseded score={score} offset={offset_milli} (manual_offset=supersede); utility kept"
                    ),
                },
            });
        }
        if !self.items.is_empty() {
            let items = self
                .items
                .iter()
                .map(|item| {
                    format!(
                        "{}:r={},per={},base={},gap={},effective={},term={}",
                        item.pool,
                        quantity_units(item.per_run),
                        item.step,
                        item.base_milli,
                        item.gap_weight_milli,
                        item.effective_milli,
                        item.term_milli
                    )
                })
                .collect::<Vec<_>>();
            let policy = self.policy.as_ref().map_or_else(
                || "none".to_owned(),
                |(policy_sha256, applied_at_unix_ms)| {
                    format!("{policy_sha256}@{applied_at_unix_ms}")
                },
            );
            reasons.push(DecisionReason {
                outcome: Outcome::new(PolicyCode::ResourceWeights),
                detail: bounded_list(
                    format!(
                        "policy={policy} term={}{} items=",
                        self.term_milli,
                        if self.capped { " capped" } else { "" }
                    ),
                    &items,
                    ";",
                ),
            });
        }
        reasons
    }
}

/// `prefix` followed by `items` joined with `separator`, counted while joining so the detail
/// takes at most 1010 bytes; the items that do not fit fold into `+<n>more`. Workflow #455 RR3:
/// the notes of computed needs list their items with it too.
pub(crate) fn bounded_list(prefix: String, items: &[String], separator: &str) -> String {
    const DETAIL_BUDGET_BYTES: usize = 1_010;
    let mut detail = prefix;
    for (index, item) in items.iter().enumerate() {
        let joint = if index == 0 { "" } else { separator };
        let rest = items.len() - index - 1;
        // Room for the fold marker should a later item not fit.
        let reserve = if rest == 0 {
            0
        } else {
            separator.len() + format!("+{rest}more").len()
        };
        if detail.len() + joint.len() + item.len() + reserve > DETAIL_BUDGET_BYTES {
            detail.push_str(joint);
            detail.push_str(&format!("+{}more", items.len() - index));
            break;
        }
        detail.push_str(joint);
        detail.push_str(item);
    }
    detail
}

/// An applied target with every T1 intermediate it recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppliedTarget {
    pub(crate) id: String,
    pub(crate) mode: TargetMode,
    /// `s_k`, added to (adjust) or replacing score and offset in (override) the effective score.
    pub(crate) task_target_milli: u64,
    pub(crate) valid_until_unix_ms: u64,
    pub(crate) inventory_expires_at_unix_ms: Option<u64>,
    capped: bool,
    policy_sha256: String,
    applied_at_unix_ms: u64,
    resource: String,
    fact_key: String,
    current: i64,
    at_least: u64,
    gap: u64,
    scale: u64,
    importance_milli: u64,
    weight_milli: u64,
    per_run: u128,
    useful: u128,
    best_useful: u128,
    /// Workflow #522 BOOK-B5-2: whether `current` is the pool's key's booked value.
    held_by_book: bool,
}

/// Workflow #522 BOOK-B5-2: `text`, a target's own text, which says at its end that the holding it
/// names came from the instance's resource book when it did (`held_by_book`), as
/// `goal_records_need` does; else `text` as it is.
fn with_held_source(mut text: String, held_by_book: bool) -> String {
    if held_by_book {
        text.push_str(HELD_BY_BOOK);
    }
    text
}

impl TargetEffect {
    pub(crate) fn applied(&self) -> Option<&AppliedTarget> {
        match self {
            Self::Applied(applied) => Some(applied),
            _ => None,
        }
    }

    /// The candidate's resource term under an active v2 policy.
    pub(crate) fn resources(&self) -> Option<&ResourceTerm> {
        match self {
            Self::Resources(term) => Some(term),
            _ => None,
        }
    }

    /// The target-level reason: applied, satisfied, pending or unmapped, each with its
    /// `resource_target_id`. Workflow #522 BOOK-B5-2: an applied or a satisfied one says last when
    /// its `current` came from the resource book ([`with_held_source`]).
    fn target_reason(&self) -> Option<DecisionReason> {
        let (code, id, detail) = match self {
            Self::None
            | Self::PolicyUnreadable { .. }
            | Self::PolicyExpired { .. }
            | Self::Resources(_) => return None,
            Self::Unmapped {
                id,
                resource,
                task,
                why,
            } => (
                PolicyCode::ResourceTargetUnmapped,
                id,
                format!("resource={resource} task={task} why={why}"),
            ),
            Self::Pending {
                id,
                fact_key,
                reason,
            } => (
                PolicyCode::ResourceTargetPending,
                id,
                format!(
                    "fact_key={fact_key} reason={}; configuration applied, waiting for a valid observation",
                    pending_name(*reason)
                ),
            ),
            Self::Satisfied {
                id,
                policy_sha256,
                applied_at_unix_ms,
                current,
                at_least,
                mode,
                held_by_book,
                ..
            } => (
                PolicyCode::ResourceTargetSatisfied,
                id,
                with_held_source(
                    format!(
                        "policy={policy_sha256} applied_at={applied_at_unix_ms} current={current} at_least={at_least} gap=0 mode={}{}",
                        mode_name(*mode),
                        if *mode == TargetMode::Override {
                            "; override released"
                        } else {
                            ""
                        }
                    ),
                    *held_by_book,
                ),
            ),
            Self::Applied(applied) => (
                PolicyCode::ResourceTargetApplied,
                &applied.id,
                with_held_source(
                    format!(
                        "policy={} applied_at={} resource={} fact_key={} mode={} current={} at_least={} gap={} scale={} importance={} weight={} per_run={} useful={} best_useful={} task_target={}{}",
                        applied.policy_sha256,
                        applied.applied_at_unix_ms,
                        applied.resource,
                        applied.fact_key,
                        mode_name(applied.mode),
                        applied.current,
                        applied.at_least,
                        applied.gap,
                        applied.scale,
                        applied.importance_milli,
                        applied.weight_milli,
                        quantity_units(applied.per_run),
                        quantity_units(applied.useful),
                        quantity_units(applied.best_useful),
                        applied.task_target_milli,
                        if applied.capped { " capped" } else { "" }
                    ),
                    applied.held_by_book,
                ),
            ),
        };
        Some(DecisionReason {
            outcome: Outcome::new(code).resource_target_id(id.as_str()),
            detail,
        })
    }
}

/// One instance's stored policy resolved once per evaluation against the active catalog and
/// the time-validity projected facts.
#[derive(Debug)]
pub(crate) struct InstanceTargets {
    ignored: Option<(&'static str, u64)>,
    policy: ResolvedPolicy,
    /// SS-1 (Alice's ruling 100): the base term of every catalog task of the instance that one
    /// valued pool weighs, whatever the stored policy. Empty under an active v2 policy, whose
    /// terms already hold the base weights.
    base: BTreeMap<String, ResourceTerm>,
    /// Workflow #455 RR3: the instance holds stored records whose needs are not stacked on its
    /// v1 policy (`goal_records_not_stacked` on each of its candidates).
    not_stacked: bool,
}

#[derive(Debug)]
enum ResolvedPolicy {
    None,
    Unreadable(Code),
    Expired {
        policy_sha256: String,
        applied_at_unix_ms: u64,
        valid_until_unix_ms: u64,
        named: BTreeSet<String>,
    },
    Active {
        /// The effect of every named task that can have a candidate on the instance.
        effects: BTreeMap<String, TargetEffect>,
        /// `(target, task, why)` of named tasks that can have no candidate on the instance
        /// (unknown, out of scope or disabled), in target and task order.
        unevaluable: Vec<(String, String, &'static str)>,
        /// #506 S3 fix round 1 (register §1.565): the pool of every target whose pool resolves on
        /// the instance, whatever its tasks map to, which a consumer's `spend_bounded` reads
        /// ([`InstanceTargets::goal_may_bound`]).
        pools: BTreeSet<String>,
    },
    ActiveV2(Box<ResolvedV2>),
}

/// An active v2 policy resolved for one instance (Workflow #335 S2b).
#[derive(Debug)]
struct ResolvedV2 {
    /// The resource term of every catalog task whose scope covers the instance.
    terms: BTreeMap<String, ResourceTerm>,
    /// The `resource_target_tasks_unevaluable` items, in target order: as for v1 each named
    /// task that can have no candidate on the instance (`<target>/<task>:<why>`), and each
    /// target without `tasks` that lapsed at catalog level (`<target>@<pool>:<why>`): its
    /// pool no longer resolves, or no task of the instance produces it.
    unevaluable: Vec<String>,
    /// The term of a candidate without an entry above: nothing weighed.
    empty: ResourceTerm,
    /// SS-6: each resolved target's gap, in target order.
    gaps: Vec<TargetGap>,
    /// Workflow #455 RR3: the notes of the needs computed from the instance's stored records,
    /// which every candidate of the instance carries after its own reasons.
    notes: Vec<DecisionReason>,
    /// #455 RR4b-2 (register §1.562): the `goal_records_need` of each target on a pool with a
    /// stacked need, in target order, with the tasks whose term carried it, as the evaluation hands
    /// them out ([`InstanceTargets::taken_needs`]).
    taken: Vec<GoalNeedTaken>,
}

/// SS-6: one resolved v2 target as a dispatch's `gap_remaining` reads it.
#[derive(Debug)]
struct TargetGap {
    pool: String,
    /// The named tasks that map; `None` covers every producing candidate.
    named: Option<BTreeSet<String>>,
    /// The gap while it is known: open (applied) or 0 (met); `None` while the inventory is
    /// pending or the target's weight does not resolve. #455 RR3b ruling 4: on a pool that writes
    /// `goal_tiers`, the need's part while it is open, else the stock's ([`GapTiers::run_gap`]).
    gap: Option<u64>,
}

impl TargetGap {
    /// Whether the target covers `task`, which produces `per_run` of its pool per run, as
    /// [`ResolvedTargetV2::covers`] decides it.
    fn covers(&self, task: &str, per_run: u128) -> bool {
        match &self.named {
            Some(named) => named.contains(task),
            None => per_run >= 1,
        }
    }
}

/// One v2 target resolved for one instance, once per evaluation.
struct ResolvedTargetV2<'a> {
    target: &'a ResourceTargetSpecV2,
    pool: &'a PoolSpec,
    /// The named tasks that map (`r >= 1`); `None` covers every producing candidate. #455 MAKE
    /// (register §1.558): for the goal the needs alone gave a pool of the kind
    /// [`PoolNeedKind::Making`], the pool's makers ([`pool_makers`]).
    named: Option<BTreeSet<&'a str>>,
    status: TargetStatus,
    /// Workflow #522 BOOK-B4a-2: whether the holding `status` reads comes from the pool's key's
    /// booked value.
    held_by_book: bool,
}

/// What a resolved v2 target contributes this evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetStatus {
    /// Step and importance resolved and the gap is open: `Γ = min(⌊I·g/S⌋, 1e6)`; #455 RR3b, on a
    /// pool that writes `goal_tiers`, the sum of its two parts ([`gap_weight`]).
    Applied {
        current: i64,
        gap: u64,
        step: u64,
        importance_milli: u64,
        gap_weight_milli: u64,
        capped: bool,
        inventory_expires_at_unix_ms: Option<u64>,
        /// #455 RR3b: the two parts of the gap on a pool that writes `goal_tiers`; `None` on any
        /// other pool, whose whole gap is weighed by one importance as before.
        tiers: Option<GapTiers>,
    },
    Satisfied {
        current: i64,
    },
    Pending {
        reason: ResourceTargetPendingReason,
    },
    /// A left-out step or importance whose pool no longer declares it.
    Unresolved {
        why: &'static str,
    },
}

/// #455 RR3b (register §1.542; `contracts/resource-targets.md`, "Resource weights (v2)"): an open
/// gap on a pool that writes `goal_tiers`, in its two parts, each with its weight over the target's
/// one step `S`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GapTiers {
    /// `g_n = max(0, N − c)`: what the recorded characters need and the holding does not cover.
    need_gap: u64,
    /// `I_n`, the pool's `goal_tiers.need_importance_milli`.
    need_importance_milli: u64,
    /// `Γ_n = min(⌊I_n·g_n/S⌋, 1 000 000)`.
    need_weight_milli: u64,
    /// `g_s = max(0, T − max(0, c − N))`: what the stored goal asks beyond that, on what the
    /// characters leave of the holding.
    stock_gap: u64,
    /// `Γ_s = min(⌊I·g_s/S⌋, C)`.
    stock_weight_milli: u64,
    /// `C`, the pool's `goal_tiers.stock_cap_milli`.
    stock_cap_milli: u64,
}

impl GapTiers {
    /// Ruling 4: the gap a dispatch reads (`gap_remaining` and the goal term of `run_cap`): the
    /// need's part while it is open, else the stock's.
    fn run_gap(self) -> u64 {
        if self.need_gap > 0 {
            self.need_gap
        } else {
            self.stock_gap
        }
    }
}

/// #455 RR3b (register §1.542; `contracts/resource-targets.md`, "Resource weights (v2)"): the gap
/// weight `Γ` of an open gap `gap = max(0, at_least − held) ≥ 1` on `pool` at the step `step` and the
/// importance `importance_milli` the target resolved to, whether the bound 1 000 000 applied, and,
/// on a pool that writes `goal_tiers`, its two parts. `need` is the need the records stack on the
/// pool at this evaluation (0 without), so the stored target itself asks `T = at_least − need`
/// (the stacking added `need` to it; 0 for a target the needs alone gave the pool). Without the
/// member, `Γ = min(⌊I·g/S⌋, 1 000 000)` as before; with it, `g_n = max(0, need − held)` and
/// `g_s = max(0, T − max(0, held − need))` (the holding goes to the characters first, `g_n + g_s =
/// gap`), `Γ = min(min(⌊I_n·g_n/S⌋, 1 000 000) + min(⌊I·g_s/S⌋, C), 1 000 000)`. The one place a
/// v2 target's gap weight is computed from its gap (a v1 policy keeps its own task scores);
/// `None` for a step of 0.
fn gap_weight(
    pool: &PoolSpec,
    (gap, at_least, held, need): (u64, u64, u64, u64),
    step: u64,
    importance_milli: u64,
) -> Option<(u64, bool, Option<GapTiers>)> {
    let Some(declared) = pool.goal_tiers else {
        let (weight_milli, capped) = task_target_milli(gap, importance_milli, step, 1, 1)?;
        return Some((weight_milli, capped, None));
    };
    let stock = at_least.saturating_sub(need);
    let need_gap = need.saturating_sub(held);
    let stock_gap = stock.saturating_sub(held.saturating_sub(need));
    let (need_weight_milli, need_capped) =
        task_target_milli(need_gap, declared.need_importance_milli, step, 1, 1)?;
    let (stock_full_milli, _) = task_target_milli(stock_gap, importance_milli, step, 1, 1)?;
    let stock_weight_milli = stock_full_milli.min(declared.stock_cap_milli);
    let total = need_weight_milli.saturating_add(stock_weight_milli);
    Some((
        total.min(MAX_RESOURCE_TARGET_MILLI),
        need_capped || total > MAX_RESOURCE_TARGET_MILLI,
        Some(GapTiers {
            need_gap,
            need_importance_milli: declared.need_importance_milli,
            need_weight_milli,
            stock_gap,
            stock_weight_milli,
            stock_cap_milli: declared.stock_cap_milli,
        }),
    ))
}

impl ResolvedTargetV2<'_> {
    /// Whether the target covers `task`, which produces `per_run` of its pool per run.
    fn covers(&self, task: &str, per_run: u128) -> bool {
        match &self.named {
            Some(named) => named.contains(task),
            None => per_run >= 1,
        }
    }

    /// #455 B3-P (register §1.522): the gap step `S` the target resolves to on its pool, its own
    /// `scale`, else the pool's ([`pool_target_terms`]); `None` when neither gives one.
    fn step(&self) -> Option<u64> {
        self.target.scale.or(pool_target_terms(self.pool).0)
    }

    /// Workflow #455 RR3: the holding and the gap the target resolved to while its inventory is
    /// known; #455 RR4b-2 (register §1.562): else why not, the observation's pending reason or
    /// a weight that does not resolve.
    fn holding(&self) -> Result<(u64, u64), NeedPending> {
        match self.status {
            TargetStatus::Applied { current, gap, .. } => Ok((current.unsigned_abs(), gap)),
            TargetStatus::Satisfied { current } => Ok((current.unsigned_abs(), 0)),
            TargetStatus::Pending { reason } => Err(NeedPending::Observation(reason)),
            TargetStatus::Unresolved { .. } => Err(NeedPending::Unresolved),
        }
    }

    /// `Γ` of a covered candidate.
    fn gap_weight_milli(&self) -> u64 {
        match self.status {
            TargetStatus::Applied {
                gap_weight_milli, ..
            } => gap_weight_milli,
            _ => 0,
        }
    }

    /// The target's `resource_targets` item; #455 RR3b: an applied one on a pool that writes
    /// `goal_tiers` names its two parts after it, `gap` and `gap_weight` staying the totals.
    /// Workflow #522 BOOK-B5-2: last, when the holding came from the resource book, that it did
    /// ([`with_held_source`]).
    fn item(&self) -> String {
        let (id, pool) = (&self.target.id, &self.pool.id);
        let TargetCondition::AtLeast { amount: at_least } = self.target.condition;
        let text = match self.status {
            TargetStatus::Applied {
                current,
                gap,
                step,
                importance_milli,
                gap_weight_milli,
                capped,
                tiers,
                ..
            } => {
                let applied = format!(
                    "{id}@{pool}:applied current={current} at_least={at_least} gap={gap} step={step} importance={importance_milli} gap_weight={gap_weight_milli}{}",
                    if capped { " capped" } else { "" }
                );
                match tiers {
                    None => applied,
                    Some(parts) => format!(
                        "{applied} need_gap={} need_importance={} need_weight={} stock_gap={} stock_weight={} stock_cap={}",
                        parts.need_gap,
                        parts.need_importance_milli,
                        parts.need_weight_milli,
                        parts.stock_gap,
                        parts.stock_weight_milli,
                        parts.stock_cap_milli
                    ),
                }
            }
            TargetStatus::Satisfied { current } => format!(
                "{id}@{pool}:satisfied current={current} at_least={at_least} gap=0 gap_weight=0"
            ),
            TargetStatus::Pending { reason } => format!(
                "{id}@{pool}:pending reason={} gap_weight=pending",
                pending_name(reason)
            ),
            TargetStatus::Unresolved { why } => {
                format!("{id}@{pool}:unresolved why={why} gap_weight=0")
            }
        };
        with_held_source(text, self.held_by_book)
    }
}

/// What resolving one target of an active policy reads.
struct TargetContext<'a> {
    catalog: &'a CompiledCatalog,
    projected_facts: &'a EvaluationFacts,
    /// #455 P2: the readings given to the pools read from rows of a list, as the resets leave them.
    given: &'a GivenPoolReadings,
    /// #455 RR3c (register §1.543): the pools the production told under a goal's gap since their
    /// reading left unread ([`crate::evaluator::produced_unread`]).
    unread: &'a BTreeSet<String>,
    instance: &'a InstanceSnapshot,
    time: EvaluationTime,
    policy_sha256: &'a str,
    applied_at_unix_ms: u64,
    /// The policy's lifetime: always one for a v1 or v2 policy; for a v3 record the earliest own
    /// lifetime of its targets that weigh, `None` when none of them has one (Workflow #455 G-R2a).
    valid_until_unix_ms: Option<u64>,
}

/// Resolves `policy` for `instance`: each target's pool once, each named task once, and the
/// inventory once per target in `projected_facts` (#455 P2: a pool read from rows of a list, in
/// `given`, as the resets leave it; #455 RR3c, register §1.543: pending, as a stale reading is,
/// while its pool is one of `unread`, [`unless_unread`]). The error names a state only a bug
/// reaches.
pub(crate) fn resolve_instance_targets(
    catalog: &CompiledCatalog,
    projected_facts: &EvaluationFacts,
    given: &GivenPoolReadings,
    unread: &BTreeSet<String>,
    instance: &InstanceSnapshot,
    policy: &InstanceTargetPolicy,
    time: EvaluationTime,
) -> Result<InstanceTargets, &'static str> {
    let resolved = match &policy.state {
        None => ResolvedPolicy::None,
        Some(TargetPolicyState::Unreadable { code }) => ResolvedPolicy::Unreadable(*code),
        Some(TargetPolicyState::Expired {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms,
            targets,
        }) => ResolvedPolicy::Expired {
            policy_sha256: policy_sha256.clone(),
            applied_at_unix_ms: *applied_at_unix_ms,
            valid_until_unix_ms: *valid_until_unix_ms,
            named: targets
                .iter()
                .flat_map(|target| target.tasks.iter().cloned())
                .collect(),
        },
        Some(TargetPolicyState::Active {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms,
            targets,
        }) => {
            let context = TargetContext {
                catalog,
                projected_facts,
                given,
                unread,
                instance,
                time,
                policy_sha256,
                applied_at_unix_ms: *applied_at_unix_ms,
                valid_until_unix_ms: Some(*valid_until_unix_ms),
            };
            let mut effects = BTreeMap::new();
            let mut unevaluable = Vec::new();
            let mut pools = BTreeSet::new();
            for target in targets {
                target_effects(&context, target, &mut effects, &mut unevaluable, &mut pools)?;
            }
            ResolvedPolicy::Active {
                effects,
                unevaluable,
                pools,
            }
        }
        Some(TargetPolicyState::ExpiredV2 {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms,
            targets,
        }) => ResolvedPolicy::Expired {
            policy_sha256: policy_sha256.clone(),
            applied_at_unix_ms: *applied_at_unix_ms,
            valid_until_unix_ms: *valid_until_unix_ms,
            named: weighed_tasks(catalog, instance, targets),
        },
        Some(TargetPolicyState::ActiveV2 {
            policy_sha256,
            applied_at_unix_ms,
            valid_until_unix_ms,
            targets,
            lapsed,
        }) => ResolvedPolicy::ActiveV2(Box::new(resolve_v2(
            &TargetContext {
                catalog,
                projected_facts,
                given,
                unread,
                instance,
                time,
                policy_sha256,
                applied_at_unix_ms: *applied_at_unix_ms,
                valid_until_unix_ms: *valid_until_unix_ms,
            },
            targets,
            lapsed,
            policy.needs.as_deref(),
        )?)),
    };
    // SS-1 (Alice's ruling 100): without an active v2 policy (none, withdrawn, expired,
    // unreadable, or v1) the pools' base valuation still weighs every producing task; a goal
    // only adds its shortfall on top.
    let base = match &resolved {
        ResolvedPolicy::ActiveV2(_) => BTreeMap::new(),
        _ => base_terms(catalog, instance)?,
    };
    Ok(InstanceTargets {
        ignored: policy.ignored,
        policy: resolved,
        base,
        not_stacked: policy
            .needs
            .as_ref()
            .is_some_and(|stacked| stacked.not_stacked),
    })
}

/// The base term of every catalog task whose scope covers `instance` and that produces at least
/// one valued pool covering it (SS-1): the resource layer of [`weigh_production`] without any
/// target. Nothing here reads a stored policy, a task's enablement, an instance override, a
/// priority, an offset or a run state.
fn base_terms(
    catalog: &CompiledCatalog,
    instance: &InstanceSnapshot,
) -> Result<BTreeMap<String, ResourceTerm>, &'static str> {
    let pools = instance_pools(catalog, instance);
    let mut terms = BTreeMap::new();
    for task in catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .filter(|task| scope_matches_instance(&task.scope, instance))
    {
        let weighed = weigh_production(
            &task.id,
            task.benefit_fixed_value_milli.is_some(),
            &task.produces,
            &pools,
            &[],
        )?;
        if weighed.items.is_empty() {
            continue;
        }
        terms.insert(
            task.id.clone(),
            ResourceTerm {
                term_milli: weighed.term_milli,
                capped: weighed.capped,
                override_target: None,
                valid_until_unix_ms: None,
                inventory_expiries: Vec::new(),
                policy: None,
                targets: Vec::new(),
                unmapped: None,
                items: weighed.items,
                lapsed_until_unix_ms: None,
                needs: Vec::new(),
            },
        );
    }
    Ok(terms)
}

/// The catalog pools whose scope covers `instance`, in catalog order.
fn instance_pools<'a>(
    catalog: &'a CompiledCatalog,
    instance: &InstanceSnapshot,
) -> Vec<&'a PoolSpec> {
    catalog
        .catalog()
        .pools
        .pools
        .iter()
        .filter(|pool| scope_matches_instance(&pool.scope, instance))
        .collect()
}

/// What [`weigh_production`] finds for one task.
struct Weighed {
    term_milli: u64,
    capped: bool,
    items: Vec<WeightItem>,
}

/// The resource layer (SS-1; Alice's ruling 100: resource weight feeds task weight, never the
/// reverse). For one task that yields `produces` per run, every pool `p` of `pools` it produces
/// weighs `T = ⌊r · W / Q⌋` with `W = B_p + Γ`: `B_p` is the pool's `valuation.base_weight_milli`
/// and counts on every instance; `Γ` is the shortfall weight of the target among `targets` that
/// covers the task for `p`, the only part a goal adds. `R = min(Σ T + ⌊Σ F⌋, 1_000_000)`. `Q` is
/// the pool's `valuation.scale`, else the step the covering target resolves to (its own `scale`,
/// else, #455 B3-P, the pool's `target_defaults.scale`), and a pool with neither is not weighed.
/// #503 FIXV (register §1.550): with `fixed_value` (the task declares a fixed value) `B_p` counts
/// 0 in `T`, so `T = ⌊r · Γ / Q⌋`: a priced product adds to `R` only the part a goal gives it, as
/// to the net benefit. The weight the net benefit charges a consumption of the pool at stays
/// `B_p + Γ` ([`ResourceTerm::pool_weights`]). For a pool without a valuation `B_p` is 0 anyway.
///
/// One-way guard: the inputs are the task's id (only to ask a target's coverage), whether it
/// declares a fixed value, its own yield declaration, the pools and the resolved targets. No
/// task's enablement, instance override, priority, offset or run state reaches this function, so
/// changing any of them for one task changes no pool weight and no other task's term.
fn weigh_production(
    task_id: &str,
    fixed_value: bool,
    produces: &[ResourceEffectSpec],
    pools: &[&PoolSpec],
    targets: &[ResolvedTargetV2<'_>],
) -> Result<Weighed, &'static str> {
    let mut items = Vec::new();
    let mut total = 0_u128;
    let mut fraction = (0_u128, 1_u128);
    for pool in pools {
        let per_run = per_run_yield(produces, &pool.id);
        if per_run == 0 {
            continue;
        }
        let covering = targets
            .iter()
            .find(|target| target.pool.id == pool.id && target.covers(task_id, per_run));
        let valuation = pool.declared_valuation();
        // #455 B3-P (register §1.522): without a valuation, the step the covering target resolves
        // to: its own, else the pool's `target_defaults`.
        let Some(step) = valuation
            .map(|valuation| valuation.scale)
            .or_else(|| covering.and_then(ResolvedTargetV2::step))
        else {
            continue;
        };
        let declared_milli =
            valuation.map_or(0, |valuation| u64::from(valuation.base_weight_milli));
        let gap_weight_milli = covering.map_or(0, ResolvedTargetV2::gap_weight_milli);
        // #503 FIXV (register §1.550): beside a fixed value the term counts no base valuation.
        let base_milli = if fixed_value { 0 } else { declared_milli };
        let effective_milli = base_milli + gap_weight_milli;
        let numerator = per_run
            .checked_mul(u128::from(effective_milli))
            .ok_or("expected production weighted amount overflow")?;
        let denominator = u128::from(step) * 1_000;
        let term_milli = numerator
            .checked_div(denominator)
            .ok_or("resource valuation step is zero")?;
        total = total
            .checked_add(term_milli)
            .ok_or("resource score sum overflow")?;
        if produces
            .iter()
            .any(|effect| effect.pool_id == pool.id && effect.expected_amount_milli.is_some())
        {
            add_score_fraction(&mut fraction, numerator % denominator, denominator)?;
        }
        items.push(WeightItem {
            pool: pool.id.clone(),
            per_run,
            step,
            base_milli,
            gap_weight_milli,
            effective_milli,
            weight_milli: declared_milli + gap_weight_milli,
            term_milli,
        });
    }
    items.sort_by(|left, right| {
        right
            .term_milli
            .cmp(&left.term_milli)
            .then_with(|| left.pool.cmp(&right.pool))
    });
    // Integer declarations retain their per-resource floor. Explicit expected
    // contributions carry their exact remainder to this final score boundary.
    total = total
        .checked_add(fraction.0 / fraction.1)
        .ok_or("resource score sum overflow")?;
    let cap = u128::from(MAX_RESOURCE_TARGET_MILLI);
    Ok(Weighed {
        term_milli: u64::try_from(total.min(cap)).map_err(|_| "resource term cap exceeds u64")?,
        capped: total > cap,
        items,
    })
}

/// The tasks of `instance` that an active v2 policy with `targets` would weigh: those producing
/// a pool that covers the instance and either declares a valuation or is the pool of a target
/// covering the task (#503 GOAL-1: the pool [`target_pool`] gives the target's `resource`, once
/// per target). An expired policy names exactly them.
fn weighed_tasks(
    catalog: &CompiledCatalog,
    instance: &InstanceSnapshot,
    targets: &[ResourceTargetSpecV2],
) -> BTreeSet<String> {
    let bundle = catalog.catalog();
    let targeted = targets
        .iter()
        .filter_map(|target| {
            target_pool(catalog, &target.resource, instance).map(|pool| (pool.id.as_str(), target))
        })
        .collect::<Vec<_>>();
    bundle
        .tasks
        .tasks
        .iter()
        .filter(|task| scope_matches_instance(&task.scope, instance))
        .filter(|task| {
            bundle.pools.pools.iter().any(|pool| {
                scope_matches_instance(&pool.scope, instance)
                    && per_run_production(task, &pool.id) >= 1
                    && (pool.declared_valuation().is_some()
                        || targeted.iter().any(|(pool_id, target)| {
                            *pool_id == pool.id
                                && target
                                    .tasks
                                    .as_ref()
                                    .is_none_or(|named| named.contains(&task.id))
                        }))
            })
        })
        .map(|task| task.id.clone())
        .collect()
}

/// Resolves an active v2 policy for one instance (Workflow #335 S2b): each target's pool, its
/// step and importance, its named tasks and its inventory once, then the resource term of
/// every catalog task whose scope covers the instance. Workflow #455 G-R2a: a v3 record's
/// `lapsed` targets weigh nothing; each task one of them covered carries its lifetime, for the
/// reason an expired v2 policy gives (empty under a v2 record). The error names a state only a
/// bug reaches.
///
/// Workflow #455 RR3: `stacked`, the needs computed from the instance's stored records as
/// [`stack_record_needs`] stacked them on `targets`, gives each covered candidate the
/// `goal_records_need` of each covering target's pool that has one, and the policy its notes.
/// #455 MAKE (register §1.558): the goal it gave a pool of the kind [`PoolNeedKind::Making`]
/// covers the pool's makers alone ([`pool_makers`]), and none at all, so it is passed over, on an
/// instance without one.
fn resolve_v2(
    context: &TargetContext<'_>,
    targets: &[ResourceTargetSpecV2],
    lapsed: &[LapsedTarget],
    stacked: Option<&StackedNeeds>,
) -> Result<ResolvedV2, &'static str> {
    use ResourceTargetsRejectionReason as Reason;
    let TargetContext {
        catalog,
        projected_facts,
        given,
        unread,
        instance,
        time,
        ..
    } = *context;
    let mut resolved = Vec::with_capacity(targets.len());
    let mut unmapped = BTreeMap::<String, (String, String, String, &'static str)>::new();
    let mut unevaluable = Vec::new();
    for target in targets {
        // #455 MAKE (register §1.558): the goal the needs alone gave a pool whose need holds a made
        // part covers the pool's makers alone; with none on the instance it is passed over (no
        // item, no need, no lapse), and the instance is judged as without it. The host gives no
        // made part without a maker; this stays a second guard. Fix round 1: nor does it land on
        // a line's pool ([`line_pool`]), on which no need lands.
        let made_by = match stacked.and_then(|computed| computed.making_from(target)) {
            None => None,
            Some(from) => {
                let makers = target_pool(catalog, &target.resource, instance)
                    .filter(|pool| !line_pool(pool))
                    .map(|pool| pool_makers(catalog, instance, pool, from))
                    .unwrap_or_default();
                if makers.is_empty() {
                    continue;
                }
                Some(makers)
            }
        };
        let mut mark_unmapped = |task: &str, why| {
            unmapped.insert(
                task.to_owned(),
                (
                    target.id.clone(),
                    target.resource.clone(),
                    task.to_owned(),
                    why,
                ),
            );
        };
        let mut lapsed = |why: &str| {
            unevaluable.push(format!("{}@{}:{why}", target.id, target.resource));
        };
        let (pool, fact_key) = match resolve_target_pool(catalog, &target.resource, instance) {
            Ok(found) => found,
            Err((reason, _)) => {
                let why = resolution_why(reason)?;
                if target.tasks.is_none() {
                    lapsed(why);
                }
                for task in target.tasks.iter().flatten() {
                    match target_task(catalog, task, instance) {
                        Ok(_) => mark_unmapped(task, why),
                        Err(reason) => unevaluable.push(format!(
                            "{}/{task}:{}",
                            target.id,
                            resolution_why(reason)?
                        )),
                    }
                }
                continue;
            }
        };
        // A target without `tasks` covers the producing candidates; when no task of the
        // instance produces its pool in the active catalog it can weigh nothing, and says so.
        // A producing task only gated this round is not a lapse. SS-1 one-way guard: the lapse
        // is a report only; the target still resolves, so no task's enablement decides any
        // weight (a disabled task has no candidate to weigh anyway).
        if target.tasks.is_none()
            && !catalog.catalog().tasks.tasks.iter().any(|task| {
                task_on_instance(task, instance).is_ok() && per_run_production(task, &pool.id) >= 1
            })
        {
            lapsed("no_producing_task");
        }
        let named = match &target.tasks {
            None => made_by,
            Some(tasks) => {
                let mut named = BTreeSet::new();
                for task in tasks {
                    match resolve_target_task(catalog, pool, task, instance) {
                        Ok(_) => {
                            named.insert(task.as_str());
                        }
                        Err(Reason::UnmappedTask) => mark_unmapped(task, "task_not_producing"),
                        // SS-1 one-way guard: a disabled named task is reported and keeps its
                        // coverage, so its enablement decides no weight.
                        Err(Reason::TaskDisabled) => {
                            named.insert(task.as_str());
                            unevaluable.push(format!("{}/{task}:task_disabled", target.id));
                        }
                        Err(reason) => unevaluable.push(format!(
                            "{}/{task}:{}",
                            target.id,
                            resolution_why(reason)?
                        )),
                    }
                }
                Some(named)
            }
        };
        // Workflow #522 BOOK-B4a-2: whether the holding comes from the instance's resource book.
        let mut held_by_book = false;
        let status = match target_terms(target, pool) {
            Err(_) => TargetStatus::Unresolved {
                why: if pool.declared_valuation().is_none() {
                    "valuation_missing"
                } else {
                    "gap_missing"
                },
            },
            Ok((step, importance_milli)) => {
                match unless_unread(
                    observe_target(projected_facts, given, instance, pool, &fact_key, time),
                    pool,
                    unread,
                ) {
                    TargetObservation::Pending { reason } => TargetStatus::Pending { reason },
                    TargetObservation::Known {
                        current,
                        fresh_until_unix_ms,
                        booked,
                        ..
                    } => {
                        held_by_book = booked;
                        let TargetCondition::AtLeast { amount } = target.condition;
                        let held = current.unsigned_abs();
                        let gap = amount.saturating_sub(held);
                        if gap == 0 {
                            TargetStatus::Satisfied { current }
                        } else {
                            // #455 RR3b: the need the records stacked on the target's pool, which
                            // splits the gap on a pool that writes `goal_tiers` (#455 MAKE fix round
                            // 1: the part a stored goal stacked, [`StackedNeeds::stacked_need`]).
                            let stacked_need = stacked
                                .and_then(|computed| computed.stacked_need(&target.resource))
                                .map_or(0, |pool_need| pool_need.need);
                            let (gap_weight_milli, capped, tiers) = gap_weight(
                                pool,
                                (gap, amount, held, stacked_need),
                                step,
                                importance_milli,
                            )
                            .ok_or("resource target gap step is zero")?;
                            TargetStatus::Applied {
                                current,
                                gap,
                                step,
                                importance_milli,
                                gap_weight_milli,
                                capped,
                                inventory_expires_at_unix_ms: fresh_until_unix_ms,
                                tiers,
                            }
                        }
                    }
                }
            }
        };
        resolved.push(ResolvedTargetV2 {
            target,
            pool,
            named,
            status,
            held_by_book,
        });
    }
    let empty = ResourceTerm {
        term_milli: 0,
        capped: false,
        override_target: None,
        valid_until_unix_ms: context.valid_until_unix_ms,
        inventory_expiries: Vec::new(),
        policy: Some((context.policy_sha256.to_owned(), context.applied_at_unix_ms)),
        targets: Vec::new(),
        unmapped: None,
        items: Vec::new(),
        lapsed_until_unix_ms: None,
        needs: Vec::new(),
    };
    let lapsed = v3::lapsed_coverage(catalog, instance, lapsed);
    let pools = instance_pools(catalog, instance);
    // #455 RR4b-2 (register §1.562): the numbers of each target's `goal_records_need`, once per
    // target, and the tasks whose term carries it, which the evaluation hands out as they are.
    let numbers = resolved
        .iter()
        .map(|target| {
            let stacked = stacked?;
            let need = stacked.stacked_need(&target.target.resource)?;
            Some(NeedNumbers::new(
                need,
                stacked.stock(&target.target.resource),
                target.holding(),
            ))
        })
        .collect::<Vec<_>>();
    let mut lifted = vec![Vec::<String>::new(); resolved.len()];
    let mut terms = BTreeMap::new();
    for task in catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .filter(|task| scope_matches_instance(&task.scope, instance))
    {
        let mut term = ResourceTerm {
            unmapped: unmapped.get(&task.id).cloned(),
            lapsed_until_unix_ms: lapsed.get(&task.id).copied(),
            ..empty.clone()
        };
        for (index, target) in resolved.iter().enumerate() {
            if !target.covers(&task.id, per_run_production(task, &target.pool.id)) {
                continue;
            }
            term.targets.push(target.item());
            // Workflow #455 RR3 (ruling 8): the need computed for the target's pool, with the
            // numbers its stacking gave (#455 MAKE fix round 1: the part it stacked).
            if let Some(stacked) = stacked
                && let Some(Some(said)) = numbers.get(index)
            {
                term.needs.push(need_reason(
                    &target.target.resource,
                    said,
                    stacked.needs.tables_sha256(),
                    target.held_by_book,
                ));
                lifted[index].push(task.id.clone());
            }
            let overriding = target.target.apply.mode == TargetMode::Override
                && matches!(target.status, TargetStatus::Applied { .. });
            if overriding {
                term.override_target = Some((
                    target.target.id.clone(),
                    target
                        .target
                        .apply
                        .manual_offset
                        .unwrap_or(ManualOffset::Keep),
                ));
            }
            if let TargetStatus::Applied {
                gap_weight_milli,
                inventory_expires_at_unix_ms: Some(expiry),
                ..
            } = target.status
                && (gap_weight_milli > 0 || overriding)
            {
                term.inventory_expiries.push(expiry);
            }
        }
        let weighed = weigh_production(
            &task.id,
            task.benefit_fixed_value_milli.is_some(),
            &task.produces,
            &pools,
            &resolved,
        )?;
        term.term_milli = weighed.term_milli;
        term.capped = weighed.capped;
        term.items = weighed.items;
        terms.insert(task.id.clone(), term);
    }
    let gaps = resolved
        .iter()
        .map(|target| TargetGap {
            pool: target.pool.id.clone(),
            named: target
                .named
                .as_ref()
                .map(|named| named.iter().map(|task| (*task).to_owned()).collect()),
            // #455 RR3b ruling 4: on a pool that writes `goal_tiers`, the need's part while it is
            // open, else the stock's.
            gap: match target.status {
                TargetStatus::Applied { gap, tiers, .. } => {
                    Some(tiers.map_or(gap, GapTiers::run_gap))
                }
                TargetStatus::Satisfied { .. } => Some(0),
                TargetStatus::Pending { .. } | TargetStatus::Unresolved { .. } => None,
            },
        })
        .collect();
    let taken = resolved
        .iter()
        .zip(numbers)
        .zip(lifted)
        .filter_map(|((target, said), tasks)| {
            said.map(|told| GoalNeedTaken {
                pool_id: target.target.resource.clone(),
                numbers: told,
                held_by_book: target.held_by_book,
                lifted: tasks,
            })
        })
        .collect();
    Ok(ResolvedV2 {
        terms,
        unevaluable,
        empty,
        gaps,
        notes: stacked
            .map(|stacked| stacked.needs.note_reasons())
            .unwrap_or_default(),
        taken,
    })
}

/// #455 MAKE (register §1.558; `contracts/resource-targets.md`, "Needs computed from the
/// records"): the makers on `instance` of `pool`, the pool of an item with a recipe whose `from`
/// items are held in the pools `from` (as the root's files write them): every catalog task that can
/// run on the instance (its scope covers it and no instance override disables it,
/// [`task_on_instance`], as the lapse of a target without `tasks` reads its producers), that
/// produces `pool` (one run's production at least 1, as a target's coverage reads it) and whose
/// `consumes` names the pool one of `from` names for the instance ([`target_pool`]). The one
/// function both halves ask: the host whether the made part is computed at all
/// ([`crate::NeedsProjection::has_maker`]), [`resolve_v2`] whom its goal covers. Read from the
/// tasks' declarations, scopes and overrides alone, never from a run state; a task an override
/// disables has no candidate, so which makers are disabled moves no pool weight and no other task's
/// term (SS-1's one-way guard): with none left the instance is as without the slice.
pub(crate) fn pool_makers<'a>(
    catalog: &'a CompiledCatalog,
    instance: &InstanceSnapshot,
    pool: &PoolSpec,
    from: &[String],
) -> BTreeSet<&'a str> {
    let inputs = from
        .iter()
        .filter_map(|resource| target_pool(catalog, resource, instance))
        .map(|input| input.id.as_str())
        .collect::<BTreeSet<_>>();
    catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .filter(|task| {
            task_on_instance(task, instance).is_ok()
                && per_run_production(task, &pool.id) >= 1
                && task
                    .consumes
                    .iter()
                    .any(|effect| inputs.contains(effect.pool_id.as_str()))
        })
        .map(|task| task.id.as_str())
        .collect()
}

/// Resolves one active target (T1) and records the effect of each task it names; #506 S3 fix
/// round 1 (register §1.565): and, when its pool resolves on the instance, that pool in `pools`.
fn target_effects(
    context: &TargetContext<'_>,
    target: &ResourceTargetSpec,
    effects: &mut BTreeMap<String, TargetEffect>,
    unevaluable: &mut Vec<(String, String, &'static str)>,
    pools: &mut BTreeSet<String>,
) -> Result<(), &'static str> {
    use ResourceTargetsRejectionReason as Reason;
    let TargetContext {
        catalog,
        projected_facts,
        given,
        unread,
        instance,
        time,
        ..
    } = *context;
    let unmapped = |task: &str, why| TargetEffect::Unmapped {
        id: target.id.clone(),
        resource: target.resource.clone(),
        task: task.to_owned(),
        why,
    };
    let (pool, fact_key) = match resolve_target_pool(catalog, &target.resource, instance) {
        Ok(resolved) => resolved,
        Err((reason, _)) => {
            let why = resolution_why(reason)?;
            for task in &target.tasks {
                match target_task(catalog, task, instance) {
                    Ok(_) => {
                        effects.insert(task.clone(), unmapped(task, why));
                    }
                    Err(reason) => {
                        unevaluable.push((target.id.clone(), task.clone(), resolution_why(reason)?))
                    }
                }
            }
            return Ok(());
        }
    };
    pools.insert(pool.id.clone());
    let mut mapped = Vec::with_capacity(target.tasks.len());
    // SS-1 one-way guard: the yield of a named task an instance override disables still counts
    // for `U`, so disabling one task never changes another task's target score.
    let mut disabled_yields = Vec::new();
    for task in &target.tasks {
        match resolve_target_task(catalog, pool, task, instance) {
            Ok(per_run) => mapped.push((task, per_run)),
            Err(Reason::UnmappedTask) => {
                effects.insert(task.clone(), unmapped(task, "task_not_producing"));
            }
            Err(Reason::TaskDisabled) => {
                if let Some(spec) = catalog
                    .catalog()
                    .tasks
                    .tasks
                    .iter()
                    .find(|spec| spec.id == *task)
                {
                    disabled_yields.push(per_run_production(spec, &pool.id));
                }
                unevaluable.push((target.id.clone(), task.clone(), "task_disabled"));
            }
            Err(reason) => {
                unevaluable.push((target.id.clone(), task.clone(), resolution_why(reason)?));
            }
        }
    }
    if mapped.is_empty() {
        return Ok(());
    }
    let TargetCondition::AtLeast { amount: at_least } = target.condition;
    let (current, inventory_expires_at_unix_ms, held_by_book) = match unless_unread(
        observe_target(projected_facts, given, instance, pool, &fact_key, time),
        pool,
        unread,
    ) {
        TargetObservation::Pending { reason } => {
            for (task, _) in mapped {
                effects.insert(
                    task.clone(),
                    TargetEffect::Pending {
                        id: target.id.clone(),
                        fact_key: fact_key.clone(),
                        reason,
                    },
                );
            }
            return Ok(());
        }
        TargetObservation::Known {
            current,
            fresh_until_unix_ms,
            booked,
            ..
        } => (current, fresh_until_unix_ms, booked),
    };
    let gap = at_least.saturating_sub(current.unsigned_abs());
    if gap == 0 {
        for (task, _) in mapped {
            effects.insert(
                task.clone(),
                TargetEffect::Satisfied {
                    id: target.id.clone(),
                    policy_sha256: context.policy_sha256.to_owned(),
                    applied_at_unix_ms: context.applied_at_unix_ms,
                    current,
                    at_least,
                    mode: target.apply.mode,
                    resource: pool.id.clone(),
                    held_by_book,
                },
            );
        }
        return Ok(());
    }
    const NO_BEST: &str = "resource target task score has a zero divisor or arithmetic overflow";
    let gap_milli = u128::from(gap) * 1_000;
    let best_useful = mapped
        .iter()
        .map(|(_, per_run)| *per_run)
        .chain(disabled_yields)
        .map(|per_run| per_run.min(gap_milli))
        .max()
        .unwrap_or(0);
    let (weight_milli, _) =
        task_target_milli(gap, target.importance_milli, target.scale, 1, 1).ok_or(NO_BEST)?;
    let valid_until_unix_ms = context
        .valid_until_unix_ms
        .ok_or("an active v1 resource target policy has no lifetime")?;
    for (task, per_run) in mapped {
        let useful = per_run.min(gap_milli);
        let (task_target_milli, capped) = task_target_milli(
            gap,
            target.importance_milli,
            target.scale,
            useful,
            best_useful,
        )
        .ok_or(NO_BEST)?;
        effects.insert(
            task.clone(),
            TargetEffect::Applied(Box::new(AppliedTarget {
                id: target.id.clone(),
                mode: target.apply.mode,
                task_target_milli,
                valid_until_unix_ms,
                inventory_expires_at_unix_ms,
                capped,
                policy_sha256: context.policy_sha256.to_owned(),
                applied_at_unix_ms: context.applied_at_unix_ms,
                resource: pool.id.clone(),
                fact_key: fact_key.clone(),
                current,
                at_least,
                gap,
                scale: target.scale,
                importance_milli: target.importance_milli,
                weight_milli,
                per_run,
                useful,
                best_useful,
                held_by_book,
            })),
        );
    }
    Ok(())
}

impl InstanceTargets {
    /// SS-1: the base term `task_id`'s candidate gains on this instance besides its effect,
    /// when one valued pool weighs it and no active v2 policy already holds the base weights.
    pub(crate) fn base_term(&self, task_id: &str) -> Option<&ResourceTerm> {
        self.base.get(task_id)
    }

    /// #455 RR4b-2 (register §1.562): the `goal_records_need` of each goal of the active v2 policy
    /// on a pool with a stacked need, with the tasks whose term carried it; none under any other
    /// policy (no record, a v1, expired or unreadable one), which stacks nothing.
    pub(crate) fn taken_needs(&self) -> &[GoalNeedTaken] {
        match &self.policy {
            ResolvedPolicy::ActiveV2(resolved) => &resolved.taken,
            _ => &[],
        }
    }

    /// SS-6 (register §1.218): the gap, in the pool's real units, of the active goal on
    /// `pool_id` that covers `task` on this instance; 0 when the goal is met; #455 RR3b ruling 4,
    /// on a pool that writes `goal_tiers`, the need's part while it is open, else the stock's, so
    /// `gap_remaining` and the goal term of `run_cap` read one number. `None` without an
    /// active goal there (no policy, or a withdrawn, expired or unreadable one) and while the
    /// gap is unknown (the inventory is pending, or the goal's weight does not resolve): absent
    /// means unknown. Under a v2 policy the goal covers the task as its shortfall weight does;
    /// a v1 goal is the one target that names the task, on its pool.
    pub(crate) fn goal_gap(&self, task: &TaskSpec, pool_id: &str) -> Option<u64> {
        match &self.policy {
            ResolvedPolicy::ActiveV2(resolved) => resolved
                .gaps
                .iter()
                .find(|target| {
                    target.pool == pool_id
                        && target.covers(&task.id, per_run_production(task, pool_id))
                })
                .and_then(|target| target.gap),
            ResolvedPolicy::Active { effects, .. } => match effects.get(&task.id) {
                Some(TargetEffect::Applied(applied)) if applied.resource == pool_id => {
                    Some(applied.gap)
                }
                Some(TargetEffect::Satisfied { resource, .. }) if resource == pool_id => Some(0),
                _ => None,
            },
            ResolvedPolicy::None
            | ResolvedPolicy::Unreadable(_)
            | ResolvedPolicy::Expired { .. } => None,
        }
    }

    /// #506 S3 (register §1.565; `contracts/remedies.md` section 4, "Schedule values"): whether
    /// this instance's goal record may bound what a dispatch of `task` spends, its gap known or
    /// not: under a v2 policy a goal on a pool the task produces that covers it as
    /// [`Self::goal_gap`] finds it, whatever its gap reads (pending included), and, fix round 1
    /// (ruling 1), any goal on a pool the task consumes, whatever it covers and whatever its gap
    /// reads (a person asked for that pool to be kept or accumulated); under a v1 policy the target
    /// that names the task, applied, met or pending, and any target whose pool, resolved on the
    /// instance, the task consumes; and a record that cannot be read, since what it would bound is
    /// not known. Without a record, and under a withdrawn or expired one, none.
    pub(crate) fn goal_may_bound(&self, task: &TaskSpec) -> bool {
        match &self.policy {
            ResolvedPolicy::ActiveV2(resolved) => resolved.gaps.iter().any(|target| {
                task.consumes
                    .iter()
                    .any(|effect| target.pool == effect.pool_id)
                    || task.produces.iter().any(|effect| {
                        target.pool == effect.pool_id
                            && target.covers(&task.id, per_run_production(task, &effect.pool_id))
                    })
            }),
            ResolvedPolicy::Active { effects, pools, .. } => {
                matches!(
                    effects.get(&task.id),
                    Some(
                        TargetEffect::Applied(_)
                            | TargetEffect::Satisfied { .. }
                            | TargetEffect::Pending { .. }
                    )
                ) || task
                    .consumes
                    .iter()
                    .any(|effect| pools.contains(&effect.pool_id))
            }
            ResolvedPolicy::Unreadable(_) => true,
            ResolvedPolicy::None | ResolvedPolicy::Expired { .. } => false,
        }
    }

    /// #455 RR3e ruling 1 (register §1.560; `contracts/resource-targets.md`, "A pool a run was told
    /// enough to close the gap on"): the pools of `unread`, those the production told under a
    /// goal's gap since their reading left unread ([`crate::evaluator::produced_unread`]), on which
    /// a goal in force covers `task` on this instance, in the order of the goals and each once.
    /// Under a v2 policy a goal covers the task as [`Self::goal_gap`] reads it; under a v1 policy
    /// the one target that names the task does, on the pool its pending inventory is observed under
    /// (`pools`, the catalog's pools by id). Empty without a goal in force. The benefit gate asks
    /// the fact refresh for these pools' readings for a candidate it holds as not positive.
    pub(crate) fn unread_goal_pools(
        &self,
        task: &TaskSpec,
        unread: &BTreeSet<String>,
        pools: &BTreeMap<&str, &PoolSpec>,
    ) -> Vec<String> {
        let mut covered = Vec::<String>::new();
        match &self.policy {
            ResolvedPolicy::ActiveV2(resolved) => {
                for target in &resolved.gaps {
                    if unread.contains(&target.pool)
                        && target.covers(&task.id, per_run_production(task, &target.pool))
                        && !covered.contains(&target.pool)
                    {
                        covered.push(target.pool.clone());
                    }
                }
            }
            ResolvedPolicy::Active { effects, .. } => {
                if let Some(TargetEffect::Pending { fact_key, .. }) = effects.get(&task.id) {
                    for effect in &task.produces {
                        let observed_under = pools.get(effect.pool_id.as_str()).is_some_and(|pool| {
                            matches!(
                                &pool.observation,
                                ObservationRef::Fact { fact_key: key }
                                | ObservationRef::ListRows { fact_key: key, .. } if key == fact_key
                            )
                        });
                        if observed_under
                            && unread.contains(&effect.pool_id)
                            && !covered.contains(&effect.pool_id)
                        {
                            covered.push(effect.pool_id.clone());
                        }
                    }
                }
            }
            ResolvedPolicy::None
            | ResolvedPolicy::Unreadable(_)
            | ResolvedPolicy::Expired { .. } => {}
        }
        covered
    }

    /// The effect `task_id`'s candidate meets on this instance.
    pub(crate) fn effect(&self, task_id: &str) -> TargetEffect {
        match &self.policy {
            ResolvedPolicy::None => TargetEffect::None,
            ResolvedPolicy::Unreadable(code) => TargetEffect::PolicyUnreadable { code: *code },
            ResolvedPolicy::Expired {
                policy_sha256,
                applied_at_unix_ms,
                valid_until_unix_ms,
                named,
            } if named.contains(task_id) => TargetEffect::PolicyExpired {
                policy_sha256: policy_sha256.clone(),
                applied_at_unix_ms: *applied_at_unix_ms,
                valid_until_unix_ms: *valid_until_unix_ms,
            },
            ResolvedPolicy::Expired { .. } => TargetEffect::None,
            ResolvedPolicy::Active { effects, .. } => {
                effects.get(task_id).cloned().unwrap_or(TargetEffect::None)
            }
            ResolvedPolicy::ActiveV2(resolved) => TargetEffect::Resources(Box::new(
                resolved
                    .terms
                    .get(task_id)
                    .unwrap_or(&resolved.empty)
                    .clone(),
            )),
        }
    }

    /// A candidate's resource target reasons, at most three, in this order: the policy-level
    /// one (the first of ignored, unreadable, expired and tasks_unevaluable that applies), the
    /// target-level one (applied, satisfied, pending or unmapped) and, for an applied override,
    /// the selection score and manual offset it supersedes. Under an active v2 policy, at most
    /// five: the policy-level one, then those of [`ResourceTerm`]. Workflow #455 RR3: then, under
    /// an active v2 policy with needs computed from the instance's stored records, one
    /// `goal_records_need` for each covering pool that has one and the instance's notes; under a
    /// v1 policy of an instance with stored records, `goal_records_not_stacked` last.
    pub(crate) fn reasons(
        &self,
        effect: &TargetEffect,
        score_milli: Option<i64>,
        offset_milli: i64,
    ) -> Vec<DecisionReason> {
        let policy_reason = if let Some((scope_kind, observed_at_unix_ms)) = self.ignored {
            Some(DecisionReason {
                outcome: Outcome::new(PolicyCode::ResourceTargetPolicyIgnored),
                detail: format!(
                    "a {scope_kind} scoped {RESOURCE_TARGETS_FACT_KEY} record (observed_at={observed_at_unix_ms}) was not written by the formal entry and is ignored"
                ),
            })
        } else if let TargetEffect::Resources(term) = effect
            && let (Some(valid_until_unix_ms), Some((policy_sha256, applied_at_unix_ms))) =
                (term.lapsed_until_unix_ms, &term.policy)
        {
            // Workflow #455 G-R2a: a lapsed v3 target covered the candidate; it says what an
            // expired v2 policy says, while the record's other targets weigh on.
            Some(DecisionReason {
                outcome: Outcome::new(PolicyCode::ResourceTargetPolicyExpired),
                detail: format!(
                    "policy={policy_sha256} applied_at={applied_at_unix_ms} valid_until={valid_until_unix_ms}"
                ),
            })
        } else {
            match (effect, &self.policy) {
                (TargetEffect::PolicyUnreadable { code }, _) => Some(DecisionReason {
                    outcome: Outcome::new(PolicyCode::ResourceTargetPolicyUnreadable),
                    detail: format!(
                        "stored policy cannot be read ({code}); instance runs base scheduling"
                    ),
                }),
                (
                    TargetEffect::PolicyExpired {
                        policy_sha256,
                        applied_at_unix_ms,
                        valid_until_unix_ms,
                    },
                    _,
                ) => Some(DecisionReason {
                    outcome: Outcome::new(PolicyCode::ResourceTargetPolicyExpired),
                    detail: format!(
                        "policy={policy_sha256} applied_at={applied_at_unix_ms} valid_until={valid_until_unix_ms}"
                    ),
                }),
                (_, ResolvedPolicy::Active { unevaluable, .. }) if !unevaluable.is_empty() => {
                    Some(DecisionReason {
                        outcome: Outcome::new(PolicyCode::ResourceTargetTasksUnevaluable),
                        detail: unevaluable_detail(unevaluable),
                    })
                }
                (_, ResolvedPolicy::ActiveV2(resolved)) if !resolved.unevaluable.is_empty() => {
                    Some(DecisionReason {
                        outcome: Outcome::new(PolicyCode::ResourceTargetTasksUnevaluable),
                        detail: bounded_list(String::new(), &resolved.unevaluable, ","),
                    })
                }
                _ => None,
            }
        };
        let mut reasons = Vec::with_capacity(3);
        reasons.extend(policy_reason);
        if let TargetEffect::Resources(term) = effect {
            reasons.extend(term.reasons(score_milli, offset_milli));
            // Workflow #455 RR3 (ruling 8): the needs computed from the instance's stored records:
            // each covering pool's, then the notes of the instance.
            reasons.extend(term.needs.iter().cloned());
            if let ResolvedPolicy::ActiveV2(resolved) = &self.policy {
                reasons.extend(resolved.notes.iter().cloned());
            }
            return reasons;
        }
        reasons.extend(effect.target_reason());
        if let Some(applied) = effect.applied()
            && applied.mode == TargetMode::Override
        {
            reasons.push(DecisionReason {
                outcome: Outcome::new(PolicyCode::ResourceTargetOverride)
                    .resource_target_id(applied.id.as_str()),
                detail: format!(
                    "superseded score={} offset={offset_milli}; utility kept",
                    score_milli.map_or_else(|| "none".to_owned(), |score| score.to_string())
                ),
            });
        }
        // Workflow #455 RR3: the stored records' needs are not stacked on a v1 policy.
        if self.not_stacked {
            reasons.push(not_stacked_reason());
        }
        reasons
    }
}

/// `<target>/<task>:<why>` items joined by commas in target and task order, counted while
/// joining so the items take at most 1010 bytes; the rest is folded into `+<n>more`.
fn unevaluable_detail(items: &[(String, String, &'static str)]) -> String {
    const ITEM_BUDGET_BYTES: usize = 1_010;
    let mut detail = String::new();
    for (index, (target, task, why)) in items.iter().enumerate() {
        let item = format!("{target}/{task}:{why}");
        let separator = usize::from(!detail.is_empty());
        if detail.len() + separator + item.len() > ITEM_BUDGET_BYTES {
            if separator == 1 {
                detail.push(',');
            }
            detail.push_str(&format!("+{}more", items.len() - index));
            break;
        }
        if separator == 1 {
            detail.push(',');
        }
        detail.push_str(&item);
    }
    detail
}

/// The `why` of an unresolvable target or task; any other reason is a resolver bug.
fn resolution_why(reason: ResourceTargetsRejectionReason) -> Result<&'static str, &'static str> {
    use ResourceTargetsRejectionReason as Reason;
    Ok(match reason {
        Reason::UnknownResource => "unknown_resource",
        Reason::ResourceNotObservable => "resource_not_observable",
        Reason::ResourceOutOfScope => "resource_out_of_scope",
        Reason::UnknownTask => "unknown_task",
        Reason::TaskOutOfScope => "task_out_of_scope",
        Reason::TaskDisabled => "task_disabled",
        Reason::UnmappedTask => "task_not_producing",
        _ => return Err("resource target resolution returned an unexpected reason"),
    })
}

pub(crate) const fn pending_name(reason: ResourceTargetPendingReason) -> &'static str {
    match reason {
        ResourceTargetPendingReason::Missing => "missing",
        ResourceTargetPendingReason::Expired => "expired",
        ResourceTargetPendingReason::LowConfidence => "low_confidence",
        ResourceTargetPendingReason::InvalidValue => "invalid_value",
    }
}

const fn rule_name(rule: TargetRule) -> &'static str {
    match rule {
        TargetRule::ShortfallLinear => "shortfall_linear",
    }
}

pub(crate) const fn mode_name(mode: TargetMode) -> &'static str {
    match mode {
        TargetMode::Adjust => "adjust",
        TargetMode::Override => "override",
    }
}

pub(crate) const fn manual_offset_name(manual_offset: ManualOffset) -> &'static str {
    match manual_offset {
        ManualOffset::Keep => "keep",
        ManualOffset::Supersede => "supersede",
    }
}

const fn weight_name(weight: TargetWeight) -> &'static str {
    match weight {
        TargetWeight::ScoreStage => "score_stage",
    }
}

/// The scheduling identifier charset `^[a-z0-9][a-z0-9._:-]*$`, 1 to 128 bytes.
fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_BYTES
        && value.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || (index > 0 && matches!(byte, b'.' | b'_' | b':' | b'-'))
        })
}

fn rejected_at(
    map: &SourceMap,
    path: String,
    reason: ResourceTargetsRejectionReason,
) -> ResourceTargetsError {
    let located = map.diagnostic(CatalogDiagnosticCode::TypeMismatch, path, "", None);
    rejected(
        located.json_path,
        located.source.line,
        located.source.column,
        reason,
    )
}

/// A rejection whose path is a bounded, control-free JSON pointer (a key may hold escaped
/// control characters; they are shown as U+FFFD) and whose position is at least 1:1.
fn rejected(
    path: String,
    line: u32,
    column: u32,
    reason: ResourceTargetsRejectionReason,
) -> ResourceTargetsError {
    let mut field_path = String::new();
    for character in path.chars() {
        let character = if character.is_control() {
            '\u{fffd}'
        } else {
            character
        };
        if field_path.len() + character.len_utf8() > MAX_REJECTION_FIELD_PATH_BYTES {
            break;
        }
        field_path.push(character);
    }
    ResourceTargetsError::Rejected(Box::new(ResourceTargetsRejection {
        field_path,
        line: line.max(1),
        column: column.max(1),
        reason,
    }))
}

// ---- Workflow #411 B16 part 2 (task reserves, `contracts/scheduling/README.md`, "Task
// Reserves"): begin ----

/// One reserve of a candidate, in the pool's real inventory units: what a run of its task leaves
/// in the pool against the least amount the task declares the pool must keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReserveView {
    pub(crate) pool_id: String,
    pub(crate) at_least: u64,
    /// The task's declared consumption of the pool: the sum of its `consumes` amounts for it, an
    /// expected consumption rounded up (SS-2g, [`consumption`]), 0 when it declares none;
    /// SCHED-C1f1: an amount read from a fact as it is in effect on the candidate's instance.
    pub(crate) consumes: u64,
    /// The pool's projected amount less `consumes`; `None` while the projected amount is
    /// unknown.
    pub(crate) after: Option<i64>,
    /// SS-6: the pool's projected amount at the evaluation that `after` is taken from; `None`
    /// while it is unknown.
    pub(crate) projected: Option<u64>,
    /// The next instant the projected amount of a regenerating pool changes.
    pub(crate) next_change_unix_ms: Option<u64>,
    /// Workflow #522 BOOK-B4a-2: whether the pool's amount is its row's in the instance's resource
    /// book, not its record's reading.
    pub(crate) booked: bool,
    /// Workflow #522 BOOK-B4a-2 fix round 1: `after` by the other of the two readings of a pool whose
    /// key has a row in force, where that one's own amount is the lower: the gate takes the reading
    /// that leaves less once the other tasks' consumption is off, which the selection fields do not
    /// take off, so they read the lower amount itself.
    pub(crate) lower_after: Option<i64>,
    /// Workflow #522 BOOK-B4b-3: the amounts of the pool's row, where it covers the runs before it. They
    /// let nothing through: they say whether a reading would lift the hold of a candidate the gate holds
    /// ([`lifting_reads`]).
    pub(crate) row: Option<RowAmounts>,
}

/// Workflow #522 BOOK-B4b-3: what the row of a pool's key says the pool holds at the evaluation,
/// without a gain no reading showed (the spendable value) and with it (the booked value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowAmounts {
    pub(crate) without_gain: u64,
    pub(crate) with_gain: u64,
}

impl ReserveView {
    /// Workflow #522 BOOK-B4b-3: this reserve with `projected`, an amount of the pool's row, as the
    /// pool's amount.
    fn by_row(&self, projected: u64) -> PolicyEvaluationResult<Self> {
        let after = i128::from(projected) - i128::from(self.consumes);
        Ok(Self {
            after: Some(amount_after(self, after)?),
            projected: Some(projected),
            booked: true,
            ..self.clone()
        })
    }

    /// Workflow #522 BOOK-B4a-2: whether `inputs`, the inputs a selection document found unknown,
    /// name a field of this reserve that is missing because the pool's amount is unknown
    /// ([`Self::fields`]).
    pub(crate) fn misses_any(&self, inputs: &BTreeSet<String>) -> bool {
        self.after.is_none()
            && ["task.after.", "task.reserve_gap."]
                .iter()
                .any(|field| inputs.contains(&format!("{field}{}", self.pool_id)))
    }

    /// The selection document's candidate fields of this reserve: `task.consumes.<pool>`
    /// always; `task.after.<pool>` and `task.reserve_gap.<pool>` (`after − at_least`) while the
    /// pool's amount is known (Workflow #522 BOOK-B4a-2 fix round 1: by [`Self::lower_after`] where
    /// there is one).
    pub(crate) fn fields(&self) -> PolicyEvaluationResult<Vec<(String, i64)>> {
        let consumes = i64::try_from(self.consumes).map_err(|_| {
            PolicyEvaluationError::overflow(format!(
                "the consumption of pool '{}' exceeds the scoring range",
                self.pool_id
            ))
        })?;
        let mut fields = vec![(format!("task.consumes.{}", self.pool_id), consumes)];
        if let Some(after) = self.lower_after.or(self.after) {
            let gap = i64::try_from(self.at_least)
                .ok()
                .and_then(|at_least| after.checked_sub(at_least))
                .ok_or_else(|| {
                    PolicyEvaluationError::overflow(format!(
                        "the reserve gap of pool '{}' exceeds the scoring range",
                        self.pool_id
                    ))
                })?;
            fields.push((format!("task.after.{}", self.pool_id), after));
            fields.push((format!("task.reserve_gap.{}", self.pool_id), gap));
        }
        Ok(fields)
    }
}

/// A task's consumption of one pool per run in thousandths of a real unit, `C`: the sum over its
/// `consumes` entries for the pool of `amount × 1000` and (SS-2g, register §1.232) a V2
/// `expected_amount_milli` as written. The net benefit reads it exactly. SS-2b: a pending `amount`
/// declares no consumption here, as an entry without the pool would. SCHED-C1f1 (register §1.303
/// SC1F-2): an `amount` read from a fact counts as `amounts` reads it, the amount in effect on an
/// instance at the evaluation or, [`Amounts::Declared`], its fallback.
pub(crate) fn consumption_milli(
    task: &TaskSpec,
    pool_id: &str,
    amounts: Amounts<'_>,
) -> PolicyEvaluationResult<u128> {
    consumption_milli_by(task, pool_id, |index, form| {
        amounts.of(&task.id, index, form)
    })
}

/// [`consumption_milli`] with the amount of each fact-driven entry (by its index in `consumes`)
/// given by `amount`: the one sum the resolution of the amounts in effect reads too.
pub(crate) fn consumption_milli_by(
    task: &TaskSpec,
    pool_id: &str,
    amount: impl Fn(usize, &ConsumptionFact) -> u64,
) -> PolicyEvaluationResult<u128> {
    task.consumes
        .iter()
        .enumerate()
        .filter(|(_, effect)| effect.pool_id == pool_id && !effect.is_pending())
        .try_fold(0_u128, |sum, (index, effect)| {
            let units = match effect.fact_amount() {
                Some(form) => amount(index, form),
                None => effect.units().unwrap_or(0),
            };
            let units = u128::from(units).checked_mul(1_000)?;
            sum.checked_add(units)?
                .checked_add(u128::from(effect.expected_amount_milli.unwrap_or(0)))
        })
        .ok_or_else(|| consumption_overflow(task, pool_id))
}

/// A task's consumption of one pool in real units, `⌈C/1000⌉` of [`consumption_milli`]: the sum
/// of its `consumes` amounts for the pool, an expected consumption (SS-2g) rounded up, so a
/// reserve is never read as safer than the expectation says. Every reader of an integer
/// consumption reads this one: the reserve views and the reserve gate, the consumption a reading
/// does not show yet, SS-2's tie key and the selection fields `task.consumes.<pool>`. A catalog
/// without an expected consumption reads the sum of before. SCHED-C1f1: with `amounts`, as
/// [`consumption_milli`] reads them.
pub(crate) fn consumption(
    task: &TaskSpec,
    pool_id: &str,
    amounts: Amounts<'_>,
) -> PolicyEvaluationResult<u64> {
    let milli = consumption_milli(task, pool_id, amounts)?;
    u64::try_from(milli.div_ceil(1_000)).map_err(|_| consumption_overflow(task, pool_id))
}

fn consumption_overflow(task: &TaskSpec, pool_id: &str) -> PolicyEvaluationError {
    PolicyEvaluationError::overflow(format!(
        "task '{}' declares a consumption of pool '{pool_id}' beyond the integer range",
        task.id
    ))
}

/// The reserve views of a task with a constant consumption, [`reserve_views_with`] at the
/// declared amounts: what the gate tests of SS-6 read.
#[cfg(test)]
pub(crate) fn reserve_views(
    task: &TaskSpec,
    projected: impl FnMut(&str) -> PolicyEvaluationResult<Option<(u64, Option<u64>)>>,
) -> PolicyEvaluationResult<Option<Vec<ReserveView>>> {
    reserve_views_with(task, Amounts::Declared, projected)
}

/// The reserve views of a task, in the order it declares its reserves; `None` when it declares
/// none. `projected` answers a pool's projected amount at the evaluation and the next instant it
/// changes, or `None` while the amount is unknown. SCHED-C1f1: `consumes` is the task's
/// consumption in effect on the candidate's instance (`amounts`), which SS-6's spend values read
/// from the view.
pub(crate) fn reserve_views_with(
    task: &TaskSpec,
    amounts: Amounts<'_>,
    mut projected: impl FnMut(&str) -> PolicyEvaluationResult<Option<(u64, Option<u64>)>>,
) -> PolicyEvaluationResult<Option<Vec<ReserveView>>> {
    let Some(reserves) = &task.reserves else {
        return Ok(None);
    };
    let mut views = Vec::with_capacity(reserves.len());
    for reserve in reserves {
        let consumes = consumption(task, &reserve.pool_id, amounts)?;
        let pool = projected(&reserve.pool_id)?;
        let after = pool
            .map(|(amount, _)| {
                i64::try_from(i128::from(amount) - i128::from(consumes)).map_err(|_| {
                    PolicyEvaluationError::overflow(format!(
                        "what task '{}' leaves in pool '{}' exceeds the integer range",
                        task.id, reserve.pool_id
                    ))
                })
            })
            .transpose()?;
        views.push(ReserveView {
            pool_id: reserve.pool_id.clone(),
            at_least: reserve.at_least,
            consumes,
            after,
            projected: pool.map(|(amount, _)| amount),
            next_change_unix_ms: pool.and_then(|(_, next)| next),
            booked: false,
            lower_after: None,
            row: None,
        });
    }
    Ok(Some(views))
}

/// Per (instance, pool): the tasks whose consumption the pool's latest reading does not show yet,
/// with that consumption, in task id order.
pub(crate) type UnshownConsumption<'a> = BTreeMap<(&'a str, &'a str), Vec<(&'a str, u64)>>;

/// Workflow #522 BOOK-B4a-2 fix round 1: the [`UnshownConsumption`] of the reserved pools by the
/// readings their reserves take, which differ by task on a pool whose key has a row in force: what
/// the records' readings do not show, and what the rows' amounts do not hold.
#[derive(Debug, Default)]
pub(crate) struct ReserveUnshown<'a> {
    pub(crate) records: UnshownConsumption<'a>,
    pub(crate) rows: UnshownConsumption<'a>,
}

impl<'a> ReserveUnshown<'a> {
    /// What the reading behind the reserve `view` does not show; the records' without a reserve.
    pub(crate) fn of(&self, view: Option<&ReserveView>) -> &UnshownConsumption<'a> {
        if view.is_some_and(|view| view.booked) {
            &self.rows
        } else {
            &self.records
        }
    }
}

/// The consumption a pool's latest reading does not show yet, per (instance, pool) of `pools`:
/// each task of the catalog that consumes the pool and whose latest dispatch on the instance is
/// at or after the pool's observation (`observed_at`), with its consumption, in task id order. A
/// pool without an observation has none. SCHED-C1f1: each task's consumption in effect on the
/// instance (`amounts`).
pub(crate) fn unshown_consumption<'a>(
    tasks: &'a [TaskSpec],
    states: &'a [TaskRuntimeSnapshot],
    pools: &BTreeSet<&'a str>,
    observed_at: impl Fn(&str) -> Option<u64>,
    amounts: &ConsumptionAmounts,
) -> PolicyEvaluationResult<UnshownConsumption<'a>> {
    let mut unshown = UnshownConsumption::new();
    for state in states {
        let Some(dispatched) = state.last_dispatched_unix_ms else {
            continue;
        };
        let Some(task) = tasks.iter().find(|task| task.id == state.task_id) else {
            continue;
        };
        for &pool_id in pools {
            if observed_at(pool_id).is_none_or(|observed| dispatched < observed) {
                continue;
            }
            let consumes = consumption(task, pool_id, amounts.on(&state.instance_id))?;
            if consumes > 0 {
                unshown
                    .entry((state.instance_id.as_str(), pool_id))
                    .or_default()
                    .push((task.id.as_str(), consumes));
            }
        }
    }
    for entries in unshown.values_mut() {
        entries.sort_unstable();
    }
    Ok(unshown)
}

/// The consumption of `pool_id` on `instance_id` that the pool's latest reading does not show
/// yet, by every task but `task_id`: what the reserve gate's step 3 takes from what a run of
/// `task_id` leaves ([`hold_reserves`]), each `(task, consumption)` in task id order. SS-6 reads
/// the same entries ([`pending_total`]), so its allowance is the gate's own number.
fn pending_consumption<'a>(
    unshown: &'a UnshownConsumption<'a>,
    instance_id: &'a str,
    pool_id: &'a str,
    task_id: &'a str,
) -> impl Iterator<Item = (&'a str, u64)> + 'a {
    unshown
        .get(&(instance_id, pool_id))
        .into_iter()
        .flatten()
        .filter(move |(other, _)| *other != task_id)
        .copied()
}

/// SS-6: the sum of [`pending_consumption`], saturating.
pub(crate) fn pending_total(
    unshown: &UnshownConsumption<'_>,
    instance_id: &str,
    pool_id: &str,
    task_id: &str,
) -> u64 {
    pending_consumption(unshown, instance_id, pool_id, task_id)
        .fold(0_u64, |sum, (_, consumes)| sum.saturating_add(consumes))
}

/// One candidate the reserve gate judges.
pub(crate) struct ReserveCandidate<'a> {
    pub(crate) task: &'a TaskSpec,
    pub(crate) instance_id: &'a str,
    pub(crate) effective_milli: i64,
    /// `None` when the task declares no reserves.
    pub(crate) views: Option<&'a [ReserveView]>,
}

/// A candidate the reserve gate holds this round: its `resource_reserve_insufficient` reason, and
/// the next step of a regenerating pool, when the evaluation should look again.
#[derive(Debug)]
pub(crate) struct ReserveHold {
    pub(crate) reason: DecisionReason,
    pub(crate) wake_unix_ms: Option<u64>,
    /// Workflow #522 BOOK-B4a-2: whether it holds because the pool's amount is unknown.
    pub(crate) amount_unknown: bool,
    /// Workflow #522 BOOK-B4b-3: the readings that would lift it ([`lifting_reads`]).
    pub(crate) reads: LiftingReads,
}

/// The reserve gate over one round's ranked candidates, given in allocation order; the answer is
/// aligned with them. On each instance the candidates are taken by `effective_milli`, the higher
/// first (a tie in allocation order), and a candidate with reserves is held when, for one of its
/// pools, in this order:
/// 1. the pool's amount is unknown (no `amount_after`);
/// 2. what it leaves, `after = projected − consumes`, is below `at_least`;
/// 3. `after` less the consumption the pool's reading does not show yet (`unshown`, other tasks
///    only) is below `at_least` (`task_id` the first such task);
/// 4. that amount less the consumption of a candidate of the instance taken before it and not
///    held is below `at_least` (`task_id` that candidate's task): of two tasks that fit alone but
///    not together, the higher score runs this round.
///
/// A candidate without reserves is never held; its consumption still counts against the others.
/// SCHED-C1f1: every consumption is the one in effect on the candidates' instance (`amounts`), and
/// a hold of a pool the candidate's consumption of which is read from a fact carries
/// `consumption` and `consumption_source`. Workflow #522 BOOK-B4a-2: `projected` and `unshown` are of
/// the one reading the candidate's reserve takes of the pool ([`ReserveUnshown::of`]). BOOK-B4b-3: a
/// hold that what the pools' covering rows hold would lift names the pools to read
/// ([`ReserveHold::reads`]), and says so where a gain no reading showed is what lacks
/// (`pool_amount_source` `book_gain_unread`); it holds all the same.
pub(crate) fn hold_reserves(
    candidates: &[ReserveCandidate<'_>],
    unshown: &ReserveUnshown<'_>,
    amounts: &ConsumptionAmounts,
) -> PolicyEvaluationResult<Vec<Option<ReserveHold>>> {
    let mut order = (0..candidates.len()).collect::<Vec<_>>();
    order.sort_by(|left, right| {
        let (left, right) = (&candidates[*left], &candidates[*right]);
        left.instance_id
            .cmp(right.instance_id)
            .then_with(|| right.effective_milli.cmp(&left.effective_milli))
    });
    let mut holds = (0..candidates.len()).map(|_| None).collect::<Vec<_>>();
    let mut kept: Vec<usize> = Vec::new();
    for index in order {
        let candidate = &candidates[index];
        kept.retain(|kept| candidates[*kept].instance_id == candidate.instance_id);
        let hold = match candidate.views {
            None => None,
            Some(views) => reserve_hold(candidate, views, &kept, candidates, unshown, amounts)?,
        };
        match hold {
            Some(mut hold) => {
                let views = candidate.views.unwrap_or_default();
                if views.iter().any(|view| view.row.is_some()) {
                    hold.reads = lifting_reads(candidate, &kept, candidates, unshown, amounts)?
                        .unwrap_or_default();
                    hold.reason = with_gain_unread(hold.reason, &hold.reads.gains);
                }
                holds[index] = Some(hold);
            }
            None => kept.push(index),
        }
    }
    Ok(holds)
}

/// Workflow #522 BOOK-B4b-3 (the coordinator's rulings of 12-26 on B4b, question 3): the readings that
/// would lift what the reserves of `candidate` hold it for, by what the covering rows of its pools hold.
/// Of each pool that fails a step of [`hold_reserves`] by the amount its reserve reads, an unknown one
/// aside: the pool's reading, where the row's amount without a gain no reading showed passes them (the
/// record's reading alone is short), or only the one with it does. `None` where a pool fails by both, or
/// has no covering row: no reading would lift that hold.
fn lifting_reads(
    candidate: &ReserveCandidate<'_>,
    kept: &[usize],
    candidates: &[ReserveCandidate<'_>],
    unshown: &ReserveUnshown<'_>,
    amounts: &ConsumptionAmounts,
) -> PolicyEvaluationResult<Option<LiftingReads>> {
    let short = |view: &ReserveView| -> PolicyEvaluationResult<bool> {
        let views = std::slice::from_ref(view);
        let hold = reserve_hold(candidate, views, kept, candidates, unshown, amounts)?;
        Ok(hold.is_some_and(|hold| !hold.amount_unknown))
    };
    let mut reads = LiftingReads::default();
    for view in candidate.views.unwrap_or_default() {
        if !short(view)? {
            continue;
        }
        let Some(row) = view.row else {
            return Ok(None);
        };
        let gain = short(&view.by_row(row.without_gain)?)?;
        if gain && short(&view.by_row(row.with_gain)?)? {
            return Ok(None);
        }
        reads.note(&view.pool_id, gain);
    }
    Ok(Some(reads))
}

/// Workflow #522 BOOK-B4b-3: whether the reserves of `candidate`, one another gate holds and what its
/// pools' covering rows hold would let through, let it run once those pools are read: none holds it by
/// itself (no other candidate counted) but for what a reading would lift ([`lifting_reads`]).
pub(crate) fn passes_once_read(
    candidate: &ReserveCandidate<'_>,
    unshown: &ReserveUnshown<'_>,
    amounts: &ConsumptionAmounts,
) -> PolicyEvaluationResult<bool> {
    Ok(lifting_reads(candidate, &[], &[], unshown, amounts)?.is_some())
}

/// The hold of one candidate with reserves, by the first of its pools that fails a step of
/// [`hold_reserves`].
fn reserve_hold(
    candidate: &ReserveCandidate<'_>,
    views: &[ReserveView],
    kept: &[usize],
    candidates: &[ReserveCandidate<'_>],
    unshown: &ReserveUnshown<'_>,
    amounts: &ConsumptionAmounts,
) -> PolicyEvaluationResult<Option<ReserveHold>> {
    for view in views {
        // SCHED-C1f1 (SC1F-4): the hold names the candidate's consumption of the pool when it is
        // read from a fact.
        let held = |after: Option<i64>, first: Option<&str>| {
            let mut hold = reserve_insufficient(view, after, first);
            hold.reason = with_values(
                hold.reason,
                amounts.values(&candidate.task.id, candidate.instance_id, &view.pool_id),
            );
            hold
        };
        let Some(after) = view.after else {
            return Ok(Some(held(None, None)));
        };
        let at_least = i128::from(view.at_least);
        if i128::from(after) < at_least {
            return Ok(Some(held(Some(after), None)));
        }
        let mut left = i128::from(after);
        let mut first = None;
        for (task_id, consumes) in pending_consumption(
            unshown.of(Some(view)),
            candidate.instance_id,
            &view.pool_id,
            &candidate.task.id,
        ) {
            left -= i128::from(consumes);
            first = first.or(Some(task_id));
        }
        if left < at_least
            && let Some(first) = first
        {
            return Ok(Some(held(Some(amount_after(view, left)?), Some(first))));
        }
        for &other in kept {
            let other = candidates[other].task;
            // SCHED-C1f1: a candidate kept before it, on the same instance, by its own amount in
            // effect there.
            let consumes = consumption(other, &view.pool_id, amounts.on(candidate.instance_id))?;
            let both = left - i128::from(consumes);
            if consumes > 0 && both < at_least {
                return Ok(Some(held(
                    Some(amount_after(view, both)?),
                    Some(other.id.as_str()),
                )));
            }
        }
    }
    Ok(None)
}

fn amount_after(view: &ReserveView, amount: i128) -> PolicyEvaluationResult<i64> {
    i64::try_from(amount).map_err(|_| {
        PolicyEvaluationError::overflow(format!(
            "what pool '{}' would hold exceeds the integer range",
            view.pool_id
        ))
    })
}

fn reserve_insufficient(
    view: &ReserveView,
    after: Option<i64>,
    first: Option<&str>,
) -> ReserveHold {
    let mut outcome = Outcome::new(PolicyCode::ResourceReserveInsufficient)
        .pool_id(view.pool_id.as_str())
        .reserve_at_least(view.at_least);
    if let Some(after) = after {
        outcome = outcome.amount_after(after);
    }
    if let Some(first) = first {
        outcome = outcome.task_id(first);
    }
    let reason = DecisionReason {
        outcome,
        detail: format!(
            "pool={} at_least={} after={} first={}",
            view.pool_id,
            view.at_least,
            after.map_or_else(|| "unknown".to_owned(), |after| after.to_string()),
            first.unwrap_or("-")
        ),
    };
    ReserveHold {
        reason: with_amount_source(reason, view.booked),
        wake_unix_ms: after.and(view.next_change_unix_ms),
        amount_unknown: after.is_none(),
        reads: LiftingReads::default(),
    }
}
// ---- Workflow #411 B16 part 2: end ----

// ---- SS-6 (register §1.218; `contracts/remedies.md` section 4, the spend values): begin ----

/// SS-6 (Alice's rulings 100 and 106): what one selected dispatch of a task hands its run about
/// spending, beside Workflow #411 B8's schedule values. The Runtime knows how much may be spent
/// and how much is still missing; the package reads the unit price and the dialog's cap on its
/// screen and turns them into a count. Every value comes from the pools' state and the task's
/// own declarations only (one-way: the resource layer reads no task state).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SpendValues {
    /// `(i, allowance)` for each entry `i` of the task's `consumes` whose pool the task also
    /// reserves, or (LF-1, register §1.509) whose lines take part ([`LineView`]), and whose
    /// projected amount is known: the gate's available amount (that projection less the other
    /// tasks' consumption the reading does not show yet) less the pool's floor (the reserve's
    /// `at_least`, the hard line, or the larger of the two where both are), at least 0. In
    /// `consumes` order. #455 SL3 (register §1.559): on a reserved pool whose spending a line in
    /// effect governs, at most the line's [`LineAllowance`] where `run_cap` has a term; a line
    /// gives no entry of its own.
    pub(crate) spend_allowances: Vec<(usize, u64)>,
    /// `(j, gap)` for each entry `j` of the task's `produces` whose pool an active goal covering
    /// the task holds with a known gap (0 when met). In `produces` order.
    pub(crate) gaps_remaining: Vec<(usize, u64)>,
    /// The runs the allowances pay for, at most the runs the goals still need and at most 1,000
    /// (the function `run_cap` below says when there is one).
    pub(crate) run_cap: Option<u64>,
}

impl SpendValues {
    pub(crate) fn is_empty(&self) -> bool {
        self.spend_allowances.is_empty() && self.gaps_remaining.is_empty() && self.run_cap.is_none()
    }

    /// `outcome` with these values: `spend_allowances` and `gaps_remaining` as records of
    /// `effect_index` and the amount, and `run_cap`; each only when there is one. An amount above
    /// the key table's integer range is recorded as its largest value, `i64::MAX`.
    pub(crate) fn add_to(&self, mut outcome: Outcome) -> Outcome {
        if !self.spend_allowances.is_empty() {
            outcome = outcome.spend_allowances(self.spend_allowances.iter().map(
                |&(index, allowance)| {
                    Record::new()
                        .effect_index(index)
                        .spend_allowance(saturated_integer(allowance))
                },
            ));
        }
        if !self.gaps_remaining.is_empty() {
            outcome = outcome.gaps_remaining(self.gaps_remaining.iter().map(|&(index, gap)| {
                Record::new()
                    .effect_index(index)
                    .gap_remaining(saturated_integer(gap))
            }));
        }
        if let Some(run_cap) = self.run_cap {
            outcome = outcome.run_cap(saturated_integer(run_cap));
        }
        outcome
    }
}

/// `value` within the key table's integer range: `i64::MAX` above it.
fn saturated_integer(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// LF-1 (register §1.509; `contracts/scheduling/README.md`, "Pool lines", "Capped spending
/// order"; `contracts/remedies.md`, section 4, "Spend values"): one pool a judged candidate
/// consumes whose lines take part in its spend values, whether or not the task reserves it: a
/// pool with a declared valuation whose lines in effect on the candidate's instance are written
/// (the instance's own set, else the catalog's; never the defaults). A pool without lines, a pool
/// without a valuation and a candidate the lines do not constrain have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineView {
    /// The pool's capacity, its reading or one of its lines gives no value at the evaluation, or
    /// the lines read break their rules: the lines' gate holds such a candidate.
    Unknown,
    /// The lines in effect, as the lines' gate reads them.
    Known(PoolLines),
}

/// LF-1: what the spend values read of a pool's lines in effect on the candidate's instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PoolLines {
    /// The lines' gate's own reading `r`, at least 0: the pool's projected amount at the
    /// evaluation less every task's consumption its reading does not show yet, the candidate's
    /// own included, so the allowance and the gate read one number.
    pub(crate) reading: u64,
    /// The task's consumption of the pool per run in effect on the instance (`⌈C/1000⌉`), as a
    /// reserve view's `consumes`.
    pub(crate) consumes: u64,
    /// The hard line `H`: the floor of the pool's allowance, or the reserve's `at_least` where
    /// the task reserves the pool and that is larger.
    pub(crate) hard_line: u64,
    /// On the head of the pool's capped episode (a candidate of its block, which the capped order
    /// dispatches with `capped_spend`): the largest reading the episode's rule reads as spent
    /// (`r ≤ S` and `r < T`: the stop line `S`, or `T − 1` when the stop line is the trigger
    /// line `T`). `None` everywhere else.
    pub(crate) spent_at: Option<u64>,
}

/// LF-1: what one pool the task consumes gives its spend values.
enum PoolSpend {
    /// The task does not reserve the pool and its lines take no part.
    Apart,
    /// The pool's projected amount, or one of its lines, gives no value.
    Unknown,
    /// The pool's allowance; one run's amount of it in effect on the instance; and, on the head
    /// of its capped episode, what the pool holds above the reading the episode is spent at.
    Known {
        allowance: u64,
        consumes: u64,
        above_spent: Option<u64>,
    },
}

/// LF-1: the [`PoolSpend`] of one pool from its reserve view (`view`, when the task reserves it)
/// and its lines (`line`, when they take part); `pending` is the consumption of the instance's
/// other tasks that the pool's latest reading does not show yet. The available amount is, for a
/// pool whose lines take part, the lines' gate's own reading `r`, and otherwise
/// `projected − pending`; the floor is the reserve's `at_least`, the hard line, or the larger of
/// the two; the allowance is the available amount less the floor, at least 0. A reserved pool
/// without lines reads exactly as SS-6 read it.
fn pool_spend(view: Option<&ReserveView>, line: Option<LineView>, pending: u64) -> PoolSpend {
    match (view, line) {
        (None, None) => PoolSpend::Apart,
        (_, Some(LineView::Unknown)) => PoolSpend::Unknown,
        (Some(view), None) => match spend_allowance(view, pending) {
            Some(allowance) => PoolSpend::Known {
                allowance,
                consumes: view.consumes,
                above_spent: None,
            },
            None => PoolSpend::Unknown,
        },
        (view, Some(LineView::Known(lines))) => {
            let available = lines.reading;
            let floor = view.map_or(lines.hard_line, |view| view.at_least.max(lines.hard_line));
            PoolSpend::Known {
                allowance: available.saturating_sub(floor),
                consumes: lines.consumes,
                above_spent: lines
                    .spent_at
                    .map(|spent_at| available.saturating_sub(spent_at)),
            }
        }
    }
}

/// SS-6's [`spend_values_with`] of a task none of whose consumed pools' lines take part: what the
/// gate tests of SS-6 read.
#[cfg(test)]
pub(crate) fn spend_values(
    task: &TaskSpec,
    views: Option<&[ReserveView]>,
    pending: impl Fn(&str) -> u64,
    pools: &[PoolSpec],
    gap: impl Fn(&str) -> Option<u64>,
) -> SpendValues {
    spend_values_with(task, views, |_| None, pending, pools, gap)
}

/// SS-6: the [`SpendValues`] of a selected dispatch of `task`. `views` are the reserve views the
/// reserve gate judged the candidate by (`None` when the task declares no reserves); LF-1
/// (register §1.509): `lines` answers, per pool, its [`LineView`] when its lines take part; and
/// `pending` answers, per pool, the consumption of the instance's other tasks that the pool's
/// latest reading does not show yet ([`pending_total`], the gate's step 3). So the allowance is
/// the gate's own available amount at the same evaluation instant less the pool's floor: the
/// reserve gate's `projected − pending`, and for a pool whose lines take part the lines' gate's
/// own reading `r` (every task's unshown consumption taken off). The package is never told it
/// may spend below the reserve line or the hard line, and an allowance below the task's declared
/// consumption of the pool, 0 included, is a candidate a gate holds (the reserve gate's
/// `projected − consumes − pending < at_least`; the lines' gate's `r − c < H`). A pool a run
/// handed a `run_cap` has spent from reads unknown until it is read after that run's end
/// ([`crate::HandedRuns`]), so no value is computed from a reading the run's turns made stale.
/// `pools` are the catalog's pools, for their base weight;
/// `gap` answers the active goal's gap on a pool for the task ([`InstanceTargets::goal_gap`]).
/// Integer arithmetic only, saturating: nothing panics or wraps. No pool's line in effect takes
/// part ([`spend_values_with_lines`], which the evaluation calls; this form is what the gate tests
/// of LF-1 and SS-6 read).
#[cfg(test)]
pub(crate) fn spend_values_with(
    task: &TaskSpec,
    views: Option<&[ReserveView]>,
    lines: impl Fn(&str) -> Option<LineView>,
    pending: impl Fn(&str) -> u64,
    pools: &[PoolSpec],
    gap: impl Fn(&str) -> Option<u64>,
) -> SpendValues {
    spend_values_with_lines(task, views, lines, |_| None, pending, pools, gap)
}

/// #455 SL3 (register §1.559; `contracts/scheduling/README.md`, "A pool whose spending a line
/// governs", "The turns"; `contracts/remedies.md`, section 4, "Spend values"): what a pool whose
/// spending a line in effect governs lets one judged candidate's run spend of it, read as the
/// pressing reads the pool: its amount `r`, the line `L` and the task's net consumption `c`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineAllowance {
    /// `max(r − L, c)`: what the pool holds above the line, or, when that is less than one run,
    /// the one run the benefit gate judged and pressed.
    pub(crate) allowance: u64,
    /// `c`, the task's net consumption of the pool per run in whole units, at least 1.
    pub(crate) consumes: u64,
}

/// `spend_values_with` with, by pool, the [`LineAllowance`] of each pool the task consumes on net
/// whose spending a line in effect on the candidate's instance governs (`lines_in_effect`; #455
/// SL3, register §1.559, the coordinator's rulings of 11-29 as corrected at 04:34, and of the fix
/// round after the review). The line adds a turns' term **and nothing else**, and only among other
/// terms: where `run_cap` has at least one term without the line, as before (a reserved pool, a
/// valued pool whose lines take part: [`pool_runs`]), such a pool gives it one more, the line's
/// turns `⌊allowance ÷ c⌋` (`⌊(r − L) ÷ c⌋` when that is at least 1, so the last turn told still
/// leaves the pool at or above the line, else 1), and the least is taken; such a pool some entry of
/// which declares no integer amount (SS-2g: by expectation) takes `run_cap` away, as a reserved
/// one does ([`line_runs`]). A pool the task does not reserve gets no `spend_allowance` from its
/// line; one it reserves keeps the reserve's, lowered to the line's allowance where that is less.
/// Where `run_cap` has no other term the line adds nothing: no `run_cap`, no `spend_allowance`;
/// such a run is one turn, and the amount's reading counts its one consumption. With no such pool
/// every value is `spend_values_with`'s of before, byte for byte.
pub(crate) fn spend_values_with_lines(
    task: &TaskSpec,
    views: Option<&[ReserveView]>,
    lines: impl Fn(&str) -> Option<LineView>,
    lines_in_effect: impl Fn(&str) -> Option<LineAllowance>,
    pending: impl Fn(&str) -> u64,
    pools: &[PoolSpec],
    gap: impl Fn(&str) -> Option<u64>,
) -> SpendValues {
    let spend = |pool_id: &str| {
        let view = reserve_view(views, pool_id);
        let line = lines(pool_id);
        if view.is_none() && line.is_none() {
            return PoolSpend::Apart;
        }
        pool_spend(view, line, pending(pool_id))
    };
    // #455 SL3: the terms without the line, as before; the line joins them only. An allowance
    // only where one is of before (the fix round: a pool the task does not reserve gets none).
    let pooled = pool_runs(task, &spend);
    let line_allowance = |pool_id: &str| pooled.and_then(|_| lines_in_effect(pool_id));
    let spend_allowances = task
        .consumes
        .iter()
        .enumerate()
        .filter_map(|(index, effect)| match spend(effect.pool_id.as_str()) {
            PoolSpend::Known { allowance, .. } => Some((
                index,
                line_allowance(effect.pool_id.as_str())
                    .map_or(allowance, |line| allowance.min(line.allowance)),
            )),
            PoolSpend::Apart | PoolSpend::Unknown => None,
        })
        .collect();
    let gaps_remaining = task
        .produces
        .iter()
        .enumerate()
        .filter_map(|(index, effect)| gap(effect.pool_id.as_str()).map(|gap| (index, gap)))
        .collect();
    SpendValues {
        spend_allowances,
        gaps_remaining,
        run_cap: run_cap(task, pooled, &line_allowance, pools, &gap),
    }
}

/// The view of `pool_id` among a candidate's reserve views.
pub(crate) fn reserve_view<'a>(
    views: Option<&'a [ReserveView]>,
    pool_id: &str,
) -> Option<&'a ReserveView> {
    views
        .into_iter()
        .flatten()
        .find(|view| view.pool_id == pool_id)
}

/// The allowance of one reserved pool: its projected amount less `pending` (the other tasks'
/// consumption its reading does not show yet) less `at_least`, at least 0; `None` while the
/// projected amount is unknown.
fn spend_allowance(view: &ReserveView, pending: u64) -> Option<u64> {
    view.projected.map(|projected| {
        projected
            .saturating_sub(pending)
            .saturating_sub(view.at_least)
    })
}

/// The sum of the declared integer per-run `amount`s of `effects` on `pool_id`; `None` when one
/// of them declares none (an `expected_amount_milli` entry, a production or, SS-2g, a
/// consumption; or, SS-2b, a pending amount) or the sum is 0. The sum saturates.
fn declared_amount(effects: &[ResourceEffectSpec], pool_id: &str) -> Option<u64> {
    effects
        .iter()
        .filter(|effect| effect.pool_id == pool_id)
        .try_fold(0_u64, |sum, effect| {
            effect.units().map(|amount| sum.saturating_add(amount))
        })
        .filter(|amount| *amount > 0)
}

/// SS-6: one run's amount of `pool_id` by `task`: `consumes`, the task's consumption of the pool
/// per run as its reserve view or (LF-1) its [`PoolLines`] hold it, the sum of its integer
/// per-run `amount`s on the pool, when every entry of the pool declares one; SCHED-C1f1 (register
/// §1.303, "Who reads it" item 7): an `amount` read from a fact is an integer, and the view holds
/// it as it is in effect on the candidate's instance. `None` when an entry declares no integer
/// amount (an `expected_amount_milli` or a pending one) or the amount is 0.
fn run_amount(task: &TaskSpec, pool_id: &str, consumes: u64) -> Option<u64> {
    task.consumes
        .iter()
        .filter(|effect| effect.pool_id == pool_id)
        .all(|effect| effect.units().is_some() || effect.fact_amount().is_some())
        .then_some(consumes)
        .filter(|amount| *amount > 0)
}

/// SS-6 `run_cap`: the spend term, the least over the pools of the task's `consumes` that take
/// part (that it also reserves, or, LF-1, whose lines take part, `spend`) of the runs each pays
/// for, at most the goal term ([`goal_runs`]) when there is one, and at most the designated effect
/// cap's ceiling [`MAX_DESIGNATED_EFFECT_REPEATS`] (1,000), so a package that reads it as a
/// `max_repeats` fact cap never ends on that cap's range check. A pool pays for ⌊allowance / the
/// task's declared consumption of the pool per run⌋; LF-1, on the head of the pool's capped
/// episode, at most ⌈what the pool holds above the reading the episode is spent at / that
/// consumption⌉: enough runs to end the episode ("Capped spending order", its plan taken run by
/// run), never below the floor. `None` when no pool it consumes takes part, when one such pool's
/// projected amount or one of its lines is unknown, or when a consumed pool that takes part has no
/// integer per-run `amount` on every entry. SS-2g (register §1.232): so a task that reserves a
/// pool it consumes by `expected_amount_milli` gets no `run_cap`; its `spend_allowance` is
/// unchanged and stops the spend. #455 B1 ruling 10 (register §1.518): a goal never takes it
/// away: a goal-driven production declared by expectation bounds it ([`goal_runs`]) instead of
/// removing it, as it did before. SCHED-C1f1: one run's amount is the one in effect on the
/// candidate's instance, which its reserve view and its lines hold ([`run_amount`]), an integer,
/// so an amount read from a fact gives a `run_cap`. `pooled` is that spend term ([`pool_runs`]).
/// #455 SL3 (register §1.559, as corrected on 11-29): where it is a term, each pool whose spending a
/// line in effect governs and that the task consumes on net adds the line's turns ([`line_runs`])
/// beside it, the least taken, and one such pool without an integer per-run amount takes it away;
/// where it is none, nothing, as before.
fn run_cap(
    task: &TaskSpec,
    pooled: Option<u64>,
    line_allowance: &impl Fn(&str) -> Option<LineAllowance>,
    pools: &[PoolSpec],
    gap: &impl Fn(&str) -> Option<u64>,
) -> Option<u64> {
    let runs = line_runs(task, pooled?, line_allowance)?;
    let cap = match goal_runs(task, pools, gap) {
        Some(needed) => runs.min(needed),
        None => runs,
    };
    Some(cap.min(u64::from(MAX_DESIGNATED_EFFECT_REPEATS)))
}

/// The spend term of [`run_cap`] over the pools that take part (`spend`), as before #455 SL3:
/// `None` when none takes part, when one is unknown, or when one has no integer per-run amount.
fn pool_runs(task: &TaskSpec, spend: &impl Fn(&str) -> PoolSpend) -> Option<u64> {
    let mut seen = BTreeSet::new();
    let mut least: Option<u64> = None;
    for effect in &task.consumes {
        if !seen.insert(effect.pool_id.as_str()) {
            continue;
        }
        let (allowance, consumes, above_spent) = match spend(effect.pool_id.as_str()) {
            PoolSpend::Apart => continue,
            PoolSpend::Unknown => return None,
            PoolSpend::Known {
                allowance,
                consumes,
                above_spent,
            } => (allowance, consumes, above_spent),
        };
        let per_run = run_amount(task, &effect.pool_id, consumes)?;
        let above_floor = allowance / per_run;
        let runs = above_spent.map_or(above_floor, |above| {
            above_floor.min(above.div_ceil(per_run))
        });
        least = Some(least.map_or(runs, |least| least.min(runs)));
    }
    least
}

/// #455 SL3 (register §1.559; `contracts/scheduling/README.md`, "A pool whose spending a line
/// governs", "The turns"): the spend term `pooled` lowered to the least, over the pools of the
/// task's `consumes` whose spending a line in effect governs and that it consumes on net
/// (`line_allowance`), of the line's turns `⌊allowance ÷ c⌋`, each pool once; `pooled` itself
/// without such a pool. The fix round after the review (as [`pool_runs`] reads a pool that takes
/// part, SS-2g): `None`, no `run_cap`, when such a pool has an entry that declares no integer
/// per-run amount ([`run_amount`]: an `expected_amount_milli` or a pending one), since one run may
/// spend more than its expectation.
fn line_runs(
    task: &TaskSpec,
    pooled: u64,
    line_allowance: &impl Fn(&str) -> Option<LineAllowance>,
) -> Option<u64> {
    let mut seen = BTreeSet::new();
    let mut least = pooled;
    for effect in &task.consumes {
        if !seen.insert(effect.pool_id.as_str()) {
            continue;
        }
        let Some(line) = line_allowance(effect.pool_id.as_str()) else {
            continue;
        };
        let per_run = run_amount(task, &effect.pool_id, line.consumes)?;
        least = least.min(line.allowance / per_run);
    }
    Some(least)
}

/// SS-6: the goal term of `run_cap`, the runs the task's goals still need. Only when no pool of
/// its `produces` carries a base weight (every one is goal-driven: no `valuation`, or a
/// `base_weight_milli` of 0); then the largest, over its produced pools with an open gap, of
/// ⌈gap / the task's declared production of the pool per run⌉: the task stays useful until its
/// largest remaining need is met. A pool whose gap is 0 (a met goal) or unknown adds nothing,
/// and with nothing left there is no goal term (ruling 102: a met goal only stops adding
/// score). `None` without a goal term. #455 B1 ruling 10 (register §1.518): a pool with an open
/// gap that declares no integer per-run `amount` on every entry (an `expected_amount_milli`
/// production) needs ⌈gap·1000 / its expected yield per run in thousandths⌉ runs, at least 1; one
/// that yields nothing per run (its amount pending) adds nothing. Before, such a pool removed
/// `run_cap` whole. #503 FIXV (register §1.550): a task with a fixed value makes no base-weight
/// test: its base value is the fixed value alone, so its goals' runs bound `run_cap` whatever
/// valuations its produced pools carry.
fn goal_runs(
    task: &TaskSpec,
    pools: &[PoolSpec],
    gap: &impl Fn(&str) -> Option<u64>,
) -> Option<u64> {
    let base_weighted = task.benefit_fixed_value_milli.is_none()
        && task.produces.iter().any(|effect| {
            pools
                .iter()
                .find(|pool| pool.id == effect.pool_id)
                .and_then(|pool| pool.declared_valuation())
                .is_some_and(|valuation| valuation.base_weight_milli > 0)
        });
    if base_weighted {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut needed = 0_u64;
    for effect in &task.produces {
        if !seen.insert(effect.pool_id.as_str()) {
            continue;
        }
        let Some(gap) = gap(effect.pool_id.as_str()).filter(|gap| *gap > 0) else {
            continue;
        };
        // #455 RR3c (register §1.543): the production per run in thousandths, read by the one
        // function the judgement of the production told under a gap reads; for an integer
        // production ⌈gap·1000 / (amount·1000)⌉ is the ⌈gap / amount⌉ of before.
        let per_run_milli = production_milli(&task.produces, &effect.pool_id);
        if per_run_milli == 0 {
            continue;
        }
        let runs = u64::try_from((u128::from(gap) * 1_000).div_ceil(per_run_milli))
            .unwrap_or(u64::MAX)
            .max(1);
        needed = needed.max(runs);
    }
    (needed > 0).then_some(needed)
}

/// Workflow #522 BOOK-B4a-2 fix round 1: whether an open gap on `pool_id` would be a goal term of the
/// `run_cap` of `task` ([`goal_runs`]): what a dispatch loses, and its turns are no longer held to,
/// while the gap of a goal there is not known.
pub(crate) fn gap_bounds_turns(task: &TaskSpec, pools: &[PoolSpec], pool_id: &str) -> bool {
    goal_runs(task, pools, &|gap_on: &str| {
        (gap_on == pool_id).then_some(1)
    })
    .is_some()
}

/// #455 RR3c (register §1.543): the task's production of `pool_id` per run in thousandths, as the
/// goal term of `run_cap` divides a gap by it ([`goal_runs`]; #455 B1 ruling 10): the sum of its
/// integer `amount`s on the pool times 1000 when every entry declares one ([`declared_amount`]),
/// else its expected yield ([`per_run_yield`]); 0 when it yields nothing per run (its amount
/// pending). The judgement of whether the production told under a pool's gap since its reading
/// reaches that gap reads it too (`crate::HandedRuns`).
pub(crate) fn production_milli(produces: &[ResourceEffectSpec], pool_id: &str) -> u128 {
    declared_amount(produces, pool_id).map_or_else(
        || per_run_yield(produces, pool_id),
        |per_run| u128::from(per_run) * 1_000,
    )
}
// ---- SS-6: end ----
