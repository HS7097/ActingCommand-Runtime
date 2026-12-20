// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::PolicyCode;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

// Workflow #477 CV-1 (register §1.507): a task's resource effect, its members' own bounds and the
// identifier's length are the contract crate's one definition, which a version 2
// `pack-catalog.json` shares; they were defined here until 0.12.78.
pub(crate) use actingcommand_contract::resource_effect::CONSUMPTION_FACT_MEMBERS;
pub use actingcommand_contract::resource_effect::{
    ConsumptionFact, EffectAmount, EffectDirection, FACT_REFERENCE_TYPE,
    MAX_EFFECT_CONFIDENCE_MILLI, MAX_EFFECTS_PER_TASK, ObservationSource, PENDING_MARKER,
    ResourceEffectSpec,
};

pub const SCHEDULING_SCHEMA_VERSION: &str = "actingcommand.scheduling.v1";
pub const SCHEDULING_SCHEMA_VERSION_V2: &str = "actingcommand.scheduling.v2";
/// The largest catalog document, the contract's one bound with a game root's `schedule.json`
/// (`actingcommand_contract::MAX_STANDARD_PACK_SCHEDULE_BYTES`). Workflow #515 CATALOG-BOUND:
/// 4 MiB (1 MiB before).
pub const MAX_DOCUMENT_BYTES: usize = 4_194_304;
/// The largest catalog, its documents together; a composed catalog's one document too
/// ([`crate::compile_composed_catalog`]). Workflow #515 CATALOG-BOUND: 16 MiB (4 MiB before).
pub const MAX_CATALOG_BYTES: usize = 16_777_216;
pub const MAX_ID_BYTES: usize =
    actingcommand_contract::resource_effect::MAX_SCHEDULING_IDENTIFIER_BYTES;
pub const MAX_TEXT_BYTES: usize = 1_024;
pub const MAX_APPROVAL_REFS: usize = 64;
pub const MAX_TASKS: usize = 4_096;
pub const MAX_POOLS: usize = 1_024;
pub const MAX_ACTIVITY_PROFILES: usize = 1_024;
pub const MAX_TIMELINE_EVENTS: usize = 4_096;
pub const MAX_PREDICATE_DEPTH: usize = 16;
pub const MAX_PREDICATE_NODES: usize = 512;
pub const MAX_REFERENCES_PER_TASK: usize = 128;
pub const MAX_WINDOWS_PER_PROFILE: usize = 128;
pub const MAX_GOALS_PER_PROFILE: usize = 128;
pub const MAX_INSTANCE_OVERRIDES_PER_TASK: usize = 128;
/// Workflow #372 K5: the most task ids one task may declare in `continues_from`.
pub const MAX_CONTINUED_TASK_IDS: usize = 8;
pub const MAX_BUDGET_COUNT: u32 = 1_000_000;
pub const MAX_CLOCK_DRIFT_MS: i64 = 604_800_000;
pub const MAX_FACT_MAX_AGE_MS: u64 = 31_536_000_000;
/// Workflow #361 R7: the bounds of a clock's `missed: skip_after` grace, one minute to seven
/// days.
pub const MIN_MISSED_GRACE_MS: u64 = 60_000;
pub const MAX_MISSED_GRACE_MS: u64 = 604_800_000;
/// Workflow #405 W1: the bounds of a `fact_time_reached` predicate's signed `offset_ms`, one day
/// before to one day after the time its fact holds.
pub const MIN_FACT_TIME_OFFSET_MS: i64 = -86_400_000;
pub const MAX_FACT_TIME_OFFSET_MS: i64 = 86_400_000;
pub const MIN_UTC_OFFSET_MINUTES: i16 = -840;
pub const MAX_UTC_OFFSET_MINUTES: i16 = 840;
pub const MIN_DST_OFFSET_MINUTES: i16 = -120;
pub const MAX_DST_OFFSET_MINUTES: i16 = 120;
pub const MIN_CANONICAL_INTEGER: i64 = -9_007_199_254_740_991;
pub const MAX_CANONICAL_INTEGER: i64 = 9_007_199_254_740_991;
/// Longest score-deferral a catalog may declare: one day.
pub const MAX_DEFER_FOR_MS: u64 = 86_400_000;
/// Largest manual priority offset magnitude accepted as evaluation input.
pub const MAX_PRIORITY_OFFSET_MILLI: i32 = 1_000_000;
/// Largest declared task value a catalog may declare.
pub const MAX_VALUE_MILLI: u32 = 1_000_000;
/// Longest eligibility age after which a score deferral turns into a promotion: one day.
pub const MAX_DEFER_AGING_CAP_MS: u64 = 86_400_000;
/// Highest relative threshold a catalog may declare.
pub const MAX_PRIORITY_PERCENTILE: u8 = 100;
/// Longest pool valuation display name, in UTF-8 bytes.
pub const MAX_VALUATION_NAME_BYTES: usize = 128;
/// Longest pool valuation display unit, in UTF-8 bytes.
pub const MAX_VALUATION_UNIT_BYTES: usize = 32;
/// Largest standing weight a pool valuation may declare, in milli per step.
pub const MAX_VALUATION_BASE_WEIGHT_MILLI: u32 = 1_000_000;
/// Largest shortfall weight a pool valuation may declare, in milli per step.
pub const MAX_VALUATION_GAP_WEIGHT_MILLI: u32 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequiredNullable<T>(pub Option<T>);

fn deserialize_required_nullable<'de, D, T>(
    deserializer: D,
) -> Result<RequiredNullable<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(RequiredNullable)
}

/// SS-3 (register §1.212): an optional run-count bound that, when written, must be a value. An
/// absent member is `None` (`default`); an explicit `null` is refused (`type_mismatch`), as the
/// V2 schemas declare and as an effect's quantity is (`effect_quantity`).
fn written_bound<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogDiagnostic {
    pub code: CatalogDiagnosticCode,
    pub severity: DiagnosticSeverity,
    pub json_path: String,
    pub source: SourceLocation,
    pub reason: String,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub schema_version: RequiredNullable<String>,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub catalog_id: RequiredNullable<String>,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub catalog_version: RequiredNullable<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogDiagnosticCode {
    DocumentTooLarge,
    CatalogTooLarge,
    InvalidJson,
    DuplicateKey,
    UnsupportedSchemaVersion,
    UnknownField,
    DescriptorMismatch,
    LimitExceeded,
    DuplicateId,
    DanglingReference,
    TypeMismatch,
    MissingRequiredField,
    PredicateUnreachable,
    PredicateUncomputable,
    LoopBudgetMissing,
    EffectIncompatible,
    ApprovalMissing,
    PrioritySelectionWithoutDocument,
    PrioritySelectionPercentileInvalid,
    /// SS-2d (register §1.235): the tasks marked `benefit_realization` form a cycle through the
    /// pools they consume and produce.
    RealizationCycle,
    /// SS-2h (register §1.289): a pool's `stop_line` and `hard_line` break their rules: one is
    /// written without the other, the stop line is not above the hard line, or one is above the
    /// pool's capacity.
    PoolLinesInvalid,
    /// SS-2h fix 1 (register §1.289; a warning): a pool writes `stop_line` and `hard_line` but no
    /// declared valuation, so its lines change nothing.
    PoolLinesUnvalued,
    /// SCHED-C1a (register §1.299): a task's `benefit_fixed_value_milli` beside
    /// `benefit_realization: true`. #503 FIXV (register §1.550): no longer beside a `produces` entry
    /// on a pool whose valuation is declared or pending, which stands beside it.
    FixedValueConflict,
    /// SCHED-C1c (register §1.299; a warning): a valued pool's lines cannot spend it: every judged
    /// consumer's run consumes more than the pool's capacity less its hard line.
    PoolLinesUnspendable,
}

impl CatalogDiagnosticCode {
    /// The registered code that this diagnostic's spelling names (Workflow #378 A2d, decision
    /// CD-8): the closed type and its serde spellings stay; the spellings that other owners
    /// also use are the contract's (`SharedCode`), the others are the policy's.
    pub const fn code(self) -> Code {
        match self {
            Self::DocumentTooLarge => SharedCode::DocumentTooLarge.code(),
            Self::CatalogTooLarge => PolicyCode::CatalogTooLarge.code(),
            Self::InvalidJson => SharedCode::InvalidJson.code(),
            Self::DuplicateKey => SharedCode::DuplicateKey.code(),
            Self::UnsupportedSchemaVersion => SharedCode::UnsupportedSchemaVersion.code(),
            Self::UnknownField => PolicyCode::UnknownField.code(),
            Self::DescriptorMismatch => PolicyCode::DescriptorMismatch.code(),
            Self::LimitExceeded => SharedCode::LimitExceeded.code(),
            Self::DuplicateId => SharedCode::DuplicateId.code(),
            Self::DanglingReference => SharedCode::DanglingReference.code(),
            Self::TypeMismatch => SharedCode::TypeMismatch.code(),
            Self::MissingRequiredField => SharedCode::MissingRequiredField.code(),
            Self::PredicateUnreachable => PolicyCode::PredicateUnreachable.code(),
            Self::PredicateUncomputable => PolicyCode::PredicateUncomputable.code(),
            Self::LoopBudgetMissing => PolicyCode::LoopBudgetMissing.code(),
            Self::EffectIncompatible => PolicyCode::EffectIncompatible.code(),
            Self::ApprovalMissing => PolicyCode::ApprovalMissing.code(),
            Self::PrioritySelectionWithoutDocument => {
                PolicyCode::PrioritySelectionWithoutDocument.code()
            }
            Self::PrioritySelectionPercentileInvalid => {
                PolicyCode::PrioritySelectionPercentileInvalid.code()
            }
            Self::RealizationCycle => PolicyCode::RealizationCycle.code(),
            Self::PoolLinesInvalid => PolicyCode::PoolLinesInvalid.code(),
            Self::PoolLinesUnvalued => PolicyCode::PoolLinesUnvalued.code(),
            Self::FixedValueConflict => PolicyCode::FixedValueConflict.code(),
            Self::PoolLinesUnspendable => PolicyCode::PoolLinesUnspendable.code(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLocation {
    pub document: SchedulingDocumentKind,
    pub source_uri: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulingDocumentKind {
    Tasks,
    Pools,
    Activity,
    Timeline,
    /// The optional fifth document: an `actingcommand.selection-policy.v1` scoring policy.
    Selection,
    /// An instance's `actingcommand.resource-targets.v1` or `.v2` policy (Workflow #308 RT-S1a,
    /// #335 S2b); not a catalog document, parsed by the same declaration parser.
    ResourceTargets,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogDescriptor {
    pub catalog_id: String,
    pub catalog_version: u64,
    pub approval_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TasksDocument {
    pub schema_version: String,
    pub catalog: CatalogDescriptor,
    pub tasks: Vec<TaskSpec>,
    /// Catalog-level score thresholds; allowed only next to a selection document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority_selection: Option<PrioritySelection>,
}

/// Turns a selection-policy score into a scheduling disposition.
///
/// A candidate whose effective score is below `defer_below_milli` is deferred for
/// `defer_for_ms`; one above `promote_above_milli` ranks ahead of every other candidate.
/// With the optional percentile pair the thresholds are taken from the cycle's own
/// candidates instead; the absolute pair stays the fallback for small cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrioritySelection {
    pub defer_below_milli: i64,
    pub defer_for_ms: u64,
    pub promote_above_milli: i64,
    /// Eligibility age that adds one milli of urgency to the utility term; absent adds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aging_ms_per_milli: Option<u32>,
    /// Nearest-rank percentile at or below which a candidate is deferred; paired with
    /// `promote_above_percentile`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defer_below_percentile: Option<u8>,
    /// Nearest-rank percentile above which a candidate is promoted; paired with
    /// `defer_below_percentile`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promote_above_percentile: Option<u8>,
    /// Eligibility age at which a candidate that would be deferred is promoted instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defer_aging_cap_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolsDocument {
    pub schema_version: String,
    pub catalog: CatalogDescriptor,
    pub pools: Vec<PoolSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityDocument {
    pub schema_version: String,
    pub catalog: CatalogDescriptor,
    pub profiles: Vec<ActivityProfile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineDocument {
    pub schema_version: String,
    pub catalog: CatalogDescriptor,
    pub events: Vec<TimelineEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogBundle {
    pub tasks: TasksDocument,
    pub pools: PoolsDocument,
    pub activity: ActivityDocument,
    pub timeline: TimelineDocument,
}

impl CatalogBundle {
    pub fn descriptors_match(&self) -> bool {
        matches!(
            self.tasks.schema_version.as_str(),
            SCHEDULING_SCHEMA_VERSION | SCHEDULING_SCHEMA_VERSION_V2
        ) && self.pools.schema_version == self.tasks.schema_version
            && self.activity.schema_version == self.tasks.schema_version
            && self.timeline.schema_version == self.tasks.schema_version
            && self.tasks.catalog == self.pools.catalog
            && self.tasks.catalog == self.activity.catalog
            && self.tasks.catalog == self.timeline.catalog
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScopeSelector {
    /// Exact registered instance alias, preserved byte-for-byte.
    Instance {
        instance_id: String,
    },
    Server {
        server_id: String,
    },
    Game {
        game_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskSpec {
    pub id: String,
    pub scope: ScopeSelector,
    pub entrypoint: OperationRef,
    pub procedure_ref: String,
    pub priority: i16,
    pub trigger: PredicateSpec,
    pub feedback_stop: PredicateSpec,
    pub consumes: Vec<ResourceEffectSpec>,
    pub produces: Vec<ResourceEffectSpec>,
    pub on_failure: FailurePolicy,
    pub sensitive: bool,
    pub next_run_clamp_ms: u64,
    pub yield_points: Vec<String>,
    pub expected_duration_ms: u64,
    pub cooldown_ms: u64,
    pub load_profile: LoadProfile,
    /// SS-3 (register §1.212): optional in an `actingcommand.scheduling.v2` document, required
    /// in V1. Absent, the task has none of the three run-count dimensions, and the member
    /// serializes as nothing at all; read it through [`TaskSpec::daily_limit`],
    /// [`TaskSpec::window_iteration_limit`] and [`TaskSpec::max_runtime_ms`]. An explicit
    /// `null` is refused (`type_mismatch`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub loop_budget: Option<LoopBudget>,
    pub strategic_weight_milli: u16,
    pub instance_overrides: Vec<InstanceTaskOverride>,
    /// Declared value of one run; absent means the task carries no utility term.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_milli: Option<u32>,
    /// Workflow #372 K5 (`actingcommand.scheduling.v2` only): the task ids of an earlier catalog
    /// this task continues. Under this catalog the task accounts as itself and these ids
    /// (`CompiledCatalog::accounting_ids`); absent, it accounts as itself alone, and the member
    /// serializes as nothing at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues_from: Option<Vec<String>>,
    /// Workflow #411 B8 (`actingcommand.scheduling.v2` only): `true` hands every policy run of
    /// this task the schedule values of its dispatch (`policy_dispatch_parameters`, read by the
    /// run as `session.dispatch.schedule.<name>`). Absent, the task carries none, and the member
    /// serializes as nothing at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_parameters: Option<bool>,
    /// Workflow #411 B16 part 2 (`actingcommand.scheduling.v2` only): the amount each named pool
    /// must still hold after a run of this task. A candidate that would leave a pool below its
    /// reserve is not admitted (`resource_reserve_insufficient`). Absent, the task has none, and
    /// the member serializes as nothing at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserves: Option<Vec<ReserveSpec>>,
    /// SS-2b (register §1.225, `actingcommand.scheduling.v2` only): `true` marks a business task
    /// whose candidates are judged by their net benefit within their tier (`contracts/scheduling/
    /// README.md`, "Net benefit within a tier"). The standard-pack composer writes it on every
    /// rule whose package is not maintenance-role; a V2 catalog may write it directly. `false`
    /// is as without the member. Absent, the member serializes as nothing at all, so a catalog
    /// without marks keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub benefit_judged: Option<bool>,
    /// SS-2d (register §1.235, `actingcommand.scheduling.v2` only): `true` marks a judged task
    /// the model verified as a realization or conversion with a real downstream use, for which
    /// one more run wastes nothing (`contracts/scheduling/README.md`, "Within tolerance"). Its
    /// candidate whose net benefit is within its rounding error may run in the last place of its
    /// tier. The standard-pack composer writes it from the `schedule.json` rule member
    /// `"realization": true`; a V2 catalog may write it directly. The compiler requires it on a
    /// `benefit_judged` task with a `consumes` and a `produces` entry, a reserve on and a fact
    /// reading of every pool it consumes, and no cycle among the marked tasks. `false` is as
    /// without the member. Absent, the member serializes as nothing at all, so a catalog without
    /// it keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub benefit_realization: Option<bool>,
    /// SS-2h (register §1.289, `actingcommand.scheduling.v2` only): `true` marks a judged task
    /// whose runs a limit counts (its own daily limit, or an income cap that counts it): the
    /// capped spending order takes it in an episode's first round only (`contracts/scheduling/
    /// README.md`, "Capped spending order"). The standard-pack composer writes it from the
    /// `schedule.json` rule member `"limited": true`; a V2 catalog may write it directly. The
    /// compiler requires `benefit_judged: true` beside it. `false` is as without the member.
    /// Absent, the member serializes as nothing at all, so a catalog without it keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub benefit_limited: Option<bool>,
    /// SCHED-C1a (register §1.299, `actingcommand.scheduling.v2` only): `V`, the value of one run
    /// of a judged task without the cost of the pools it consumes, in milli of the value unit its
    /// instance's valuations weigh in (`contracts/scheduling/README.md`, "Fixed values written in
    /// the pack"). With it the task's net benefit is `V` less the cost of what it consumes, and
    /// its `produces` are read by that benefit only for their goal terms (a goal's gap weight).
    /// The standard-pack composer writes it from the `schedule.json` rule member
    /// `fixed_value_milli`; a V2 catalog may write it directly. #503 FIXV (register §1.550): the
    /// compiler holds it to `−(2^53−1)..=2^53−1`, 0 included, and to `benefit_judged: true`, and
    /// refuses it beside `benefit_realization: true` (`fixed_value_conflict`); a priced or pending
    /// product beside it stands, its base valuation not read by the benefit. It is not
    /// `value_milli`, the score stage's utility term. Absent, the member serializes as nothing at
    /// all, so a catalog without it keeps its hash; an explicit `null` is refused
    /// (`type_mismatch`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub benefit_fixed_value_milli: Option<i64>,
    /// Workflow #437 ORD-1a (register §1.352, `actingcommand.scheduling.v2` only): the longest
    /// time, in milliseconds, a candidate of the task may wait in its device's queue while another
    /// application of the device is in front (`contracts/scheduling/v2/README.md`). Only the order
    /// within a device group of several reads it; a task without it takes that order's default.
    /// A `schedule.json` rule writes it as any V2 member, and it passes through to the composed
    /// task. The compiler holds it to [`MIN_QUEUE_WAIT_MS`]`..=`[`MAX_QUEUE_WAIT_MS`]. Absent, the
    /// member serializes as nothing at all, so a catalog without it keeps its hash; an explicit
    /// `null` is refused (`type_mismatch`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub max_queue_wait_ms: Option<u64>,
    /// Workflow #455 G-R2s (register §1.369, `actingcommand.scheduling.v2` only), withdrawn by
    /// Workflow #455 G-R2x (register §1.499, 0.12.77): the irreversible mark the standard-pack
    /// composer of 0.12.60 to 0.12.76 wrote, `true`, on a task whose package could do something
    /// irreversible (`contracts/standard-pack-schedule.md`, "The irreversible mark"). It stays
    /// readable and **has no effect**: a catalog generation those releases composed carries it,
    /// its catalog hash is computed over it, and the Runtime compiles every generation its
    /// dispatches and decision memories name at its start, so the member is read, kept as read
    /// and hashed as before, and nothing reads its value. No composer writes it any more, a
    /// `schedule.json` rule that writes it is still refused, and a V1 document that names it is
    /// still refused as an unknown member. Absent, the member serializes as nothing at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub irreversible_reach: Option<bool>,
    /// Workflow #500 SV-2 (register §1.511, `actingcommand.scheduling.v2` only): the values a
    /// dispatch of the task hands its run for its package's variables, by the variable's name (the
    /// `schedule.json` rule member `variables`, which the standard-pack composer passes through and
    /// holds to the package's declaration; `contracts/package-variables.md`, "The run"). A
    /// variable the task carries is handed its value with the source `rule`; while a value set on
    /// the application for it differs, the task's candidate there is held back. The compiler holds
    /// it to 1 to [`MAX_TASK_VARIABLES`] names of a variable's form, each with a value of a
    /// variable's kind whose compact text is at most 1024 bytes. Absent, the member serializes as
    /// nothing at all, so a catalog without it keeps its hash; an explicit `null` is refused
    /// (`type_mismatch`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub variables: Option<BTreeMap<String, serde_json::Value>>,
}

impl TaskSpec {
    /// SS-2b: whether the catalog marks the task as judged by its net benefit.
    pub fn is_benefit_judged(&self) -> bool {
        self.benefit_judged == Some(true)
    }

    /// SS-2d: whether the catalog marks the task as a model-verified realization.
    pub fn is_benefit_realization(&self) -> bool {
        self.benefit_realization == Some(true)
    }

    /// SS-2h: whether the catalog marks the task's runs as counted by a limit.
    pub fn is_benefit_limited(&self) -> bool {
        self.benefit_limited == Some(true)
    }
}

/// Workflow #411 B16 part 2: one reserve of a task, in the pool's real inventory units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReserveSpec {
    pub pool_id: String,
    /// The least amount the pool must hold after a run of the task: `0..=capacity` (#386 CF-5:
    /// the compiler checks no bound against a capacity read from a fact).
    pub at_least: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceTaskOverride {
    /// Exact registered instance alias.
    pub instance_id: String,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub enabled: RequiredNullable<bool>,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub priority: RequiredNullable<i16>,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub strategic_weight_milli: RequiredNullable<u16>,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub load_profile: RequiredNullable<LoadProfile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationRef {
    pub operation_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LoadProfile {
    Light,
    Heavy,
    Weighted {
        cpu_milli: u16,
        gpu_milli: u16,
        io_milli: u16,
    },
}

/// A task's run-count bounds. SS-3 (register §1.212): in an `actingcommand.scheduling.v2`
/// document each item is optional on its own, and an item that is not written is no dimension:
/// admission reserves nothing for it, the retry round does not judge it, Workflow #411 B8 hands
/// no schedule value for it and the strategy report estimates from the other bounds. A written
/// item applies as before. V1 requires all three. An absent item serializes as nothing at all;
/// an explicit `null` is refused (`type_mismatch`), as it was before SS-3.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoopBudget {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub daily_limit: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub window_iteration_limit: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub max_runtime_ms: Option<u64>,
}

impl TaskSpec {
    /// SS-3: the task's written `loop_budget.daily_limit`, if any.
    pub fn daily_limit(&self) -> Option<u32> {
        self.loop_budget
            .as_ref()
            .and_then(|budget| budget.daily_limit)
    }

    /// SS-3: the task's written `loop_budget.window_iteration_limit`, if any.
    pub fn window_iteration_limit(&self) -> Option<u32> {
        self.loop_budget
            .as_ref()
            .and_then(|budget| budget.window_iteration_limit)
    }

    /// SS-3: the task's written `loop_budget.max_runtime_ms`, if any. Without it a window's
    /// cumulative runtime has no bound and the expected duration E no ceiling; the per-run
    /// deadline is unchanged.
    pub fn max_runtime_ms(&self) -> Option<u64> {
        self.loop_budget
            .as_ref()
            .and_then(|budget| budget.max_runtime_ms)
    }

    /// SS-3: `duration_ms` at most the task's written `max_runtime_ms`, or unchanged without
    /// one.
    pub fn runtime_capped(&self, duration_ms: u64) -> u64 {
        self.max_runtime_ms()
            .map_or(duration_ms, |ceiling| duration_ms.min(ceiling))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailurePolicy {
    pub action: FailureAction,
    pub retry_limit: u16,
    pub retry_backoff_ms: u64,
    pub escalation_threshold: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureAction {
    Continue,
    Pause,
}

/// SCHED-C1f1 (register §1.303 SC1F-6): the configuration-manifest subsystem of a Runtime that
/// reads a `consumes` entry's `amount` written as a fact; a `schedule.json` whose rule writes one
/// names it in `requires`, so an older Runtime refuses the file instead of misreading it.
pub const CONSUMPTION_FACT_SUBSYSTEM: &str = "consumption_fact";

/// A member that must be present and may be null: with `deserialize_with`, an absent member is
/// `missing field`, not `None`.
fn required_nullable_u64<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u64>, D::Error> {
    Option::<u64>::deserialize(deserializer)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PredicateSpec {
    All {
        predicates: Vec<PredicateSpec>,
    },
    Any {
        predicates: Vec<PredicateSpec>,
    },
    Not {
        predicate: Box<PredicateSpec>,
    },
    Clock {
        schedule: ClockSchedule,
        /// Workflow #361 R7 (`actingcommand.scheduling.v2` only): what becomes of an occurrence
        /// that is not served in time. Absent, an occurrence stays due until the pair is next
        /// dispatched, and the member serializes as nothing at all.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        missed: Option<MissedSlotRule>,
    },
    TimelineActive {
        event_id: String,
    },
    ResourceProjection {
        pool_id: String,
        comparison: Comparison,
        /// An integer, or (#386 CF-5, `actingcommand.scheduling.v2` only) a fact of the pool's
        /// scope plus an integer offset ([`ProjectionComparand`]).
        value: ProjectionComparand,
    },
    Fact {
        scope: ScopeSelector,
        fact_key: String,
        comparison: Comparison,
        /// A typed value, or (#386 CF-4, `actingcommand.scheduling.v2` only) another fact of
        /// this predicate's scope plus an integer offset ([`FactComparand`]).
        value: FactComparand,
        max_age_ms: Option<u64>,
        /// SS-5 (register §1.223; `actingcommand.scheduling.v2` only, optional): what the
        /// predicate is while its fact is unknown. `probe`: the fact is one the task's own package
        /// reads, so an unknown value admits the task once per unknown period (true with
        /// `fact_probe`), and after a successful run dispatched in that period the predicate is
        /// false until a reading or the next reset or expiry. Absent, an unknown fact makes the
        /// predicate unknown as before, and the member serializes as nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_unknown: Option<FactUnknownRule>,
    },
    RecordDeadline {
        scope: ScopeSelector,
        fact_key: String,
        timestamp_field: String,
        within_ms: u64,
        max_age_ms: Option<u64>,
    },
    /// Workflow #405 W1 (`actingcommand.scheduling.v2` only): true once the `timestamp_ms` value
    /// of the fact at (`scope`, `fact_key`) plus the signed `offset_ms` has come. Every member is
    /// required; `max_age_ms` is nullable.
    FactTimeReached {
        scope: ScopeSelector,
        fact_key: String,
        offset_ms: i64,
        #[serde(deserialize_with = "required_nullable_u64")]
        max_age_ms: Option<u64>,
        /// SCH-M CF-1 (optional): with `true`, a time the fact holds is served once: after the
        /// task's latest run succeeded and was dispatched at or after the time plus `offset_ms`
        /// and the reading's observation, the predicate is false until a newer reading. Absent,
        /// it serializes as nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        once_per_reading: Option<bool>,
    },
    DependencyCompleted {
        task_id: String,
        terminal_states: Vec<TaskTerminalState>,
        /// SCH-M CF-1 (`actingcommand.scheduling.v2` only, optional): with `true`, the predicate
        /// is an edge: true once per new terminal of the predecessor in `terminal_states`, until
        /// this task has run successfully since it. Absent or `false`, the level semantics; an
        /// absent member serializes as nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since_own_run: Option<bool>,
    },
    Outcome {
        task_id: String,
        outcome_key: String,
        comparison: Comparison,
        value: FactValue,
    },
    /// The coordinator's ruling of 12-20 (`contracts/scheduling/README.md`, "Once per activity
    /// window"): `{"kind": "once_per_window"}`, no other member. True while the task's latest run
    /// on the decision's instance has not settled as a success in the instance's current activity
    /// window, whatever its outcome key (never run, failed, cancelled, settled in an earlier
    /// window); false once it has, waking at the window's end. It names no time. It stands in a
    /// trigger, in `all` and `any`; under a `not` and in a `feedback_stop` it is refused. A
    /// `schedule.json` that writes one names [`TRIGGER_ONCE_PER_WINDOW_SUBSYSTEM`] in `requires`.
    OncePerWindow {},
}

/// The coordinator's ruling of 12-20: the `kind` of [`PredicateSpec::OncePerWindow`], as written.
pub const ONCE_PER_WINDOW_KIND: &str = "once_per_window";

/// The coordinator's ruling of 12-20 (`contracts/standard-pack-schedule.md`, "`requires`"): the
/// configuration-manifest subsystem of a Runtime that reads a `once_per_window` predicate; a
/// `schedule.json` whose rule's `trigger` or `feedback_stop` writes one names it in `requires`. No
/// Runtime before 0.12.181 names it, so every such Runtime refuses the file
/// (`schedule_requires_missing`) and keeps the game's last good rules.
pub const TRIGGER_ONCE_PER_WINDOW_SUBSYSTEM: &str = "trigger_once_per_window";

/// SS-5 (register §1.223): a `fact` predicate's rule for an unknown fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactUnknownRule {
    /// The fact is a reading the task's own package declares (a reading mark, so a `resource.`
    /// or `inventory.` key of the instance's scope): while it is unknown the task is admitted once
    /// per unknown period, so its run reads the fact.
    Probe,
}

/// SS-5 (register §1.223): the configuration-manifest subsystem of a Runtime that reads a `fact`
/// predicate's `on_unknown`. A `schedule.json` whose rule writes the member names it in
/// `requires`, so an older Runtime refuses the file instead of misreading it.
pub const FACT_UNKNOWN_PROBE_SUBSYSTEM: &str = "fact_unknown_probe";

/// Workflow #361 R7: a clock predicate's rule for an occurrence that was not served in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MissedSlotRule {
    /// The occurrence is due only before `occurrence + grace_ms`; after it the occurrence is
    /// skipped, and the clock waits for its next occurrence.
    SkipAfter { grace_ms: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClockSchedule {
    Interval {
        clock_source: ClockSource,
        every_ms: u64,
        anchor_ms: u64,
    },
    At {
        clock_source: ClockSource,
        at_ms: u64,
    },
    Daily {
        clock_source: ClockSource,
        minutes_of_day: Vec<u16>,
    },
    Weekly {
        clock_source: ClockSource,
        weekday: u8,
        minute_of_day: u16,
    },
    /// #477 CK-1 (register §1.510): minute `minute_of_day` (0 to 1439) of day `day_of_month` (1 to
    /// [`MAX_CLOCK_DAY_OF_MONTH`], a day every month has) of every month of the Gregorian
    /// calendar, in the clock source's local time, reached as [`ClockSchedule::Weekly`] reaches
    /// it. A `schedule.json` that writes one names [`CLOCK_MONTHLY_SUBSYSTEM`] in `requires`.
    Monthly {
        clock_source: ClockSource,
        day_of_month: u8,
        minute_of_day: u16,
    },
}

/// #477 CK-1 (register §1.510): the `kind` of [`ClockSchedule::Monthly`], as written.
pub const CLOCK_MONTHLY_KIND: &str = "monthly";

/// #477 CK-1: the last day of the month a monthly clock may name (the first is 1): 29, 30 and 31
/// are not days of every month.
pub const MAX_CLOCK_DAY_OF_MONTH: u8 = 28;

/// #477 CK-1 (register §1.510; `contracts/standard-pack-schedule.md`, "`requires`"): the
/// configuration-manifest subsystem of a Runtime that reads a clock of the kind `monthly`; a
/// `schedule.json` whose rule's clock or timeline event writes one names it in `requires`. No
/// Runtime of 0.12.82 names it, so every Runtime of that version refuses such a file
/// (`schedule_requires_missing`) and keeps the game's last good rules.
pub const CLOCK_MONTHLY_SUBSYSTEM: &str = "clock_monthly";

/// Selects the independently pinned clock coordinate used by a schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClockSource {
    Local,
    Server {
        timezone_id: String,
        utc_offset_minutes: i16,
        dst_offset_minutes: i16,
        maintenance_drift_ms: i64,
    },
    Reveal {
        reveal_source: String,
        timezone_id: String,
        utc_offset_minutes: i16,
        dst_offset_minutes: i16,
        maintenance_drift_ms: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    Eq,
    NotEq,
    LessThan,
    LessThanOrEqual,
    GreaterThan,
    GreaterThanOrEqual,
    Contains,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum FactValue {
    Boolean(bool),
    Integer(i64),
    String(String),
    TimestampMs(u64),
    DurationMs(u64),
    RecordList(Vec<BTreeMap<String, FactScalar>>),
}

/// #386 CF-4: the configuration-manifest subsystem of a Runtime that reads fact references; a
/// `schedule.json` that writes one names it in `requires`.
pub const FACT_REFERENCE_SUBSYSTEM: &str = "fact_reference";

/// What a `fact` predicate compares its fact with (#386 CF-4, Alice 10-26: a red line is the
/// current cap less a margin, never a fixed number).
///
/// - [`FactComparand::Value`]: a typed value, written and hashed exactly as [`FactValue`].
/// - [`FactComparand::Fact`]: `{"type": "fact", "fact_key": <key>, "offset": <integer>}`, the
///   value of the fact `fact_key` in the predicate's own scope plus `offset`; both facts are
///   integers (`actingcommand.scheduling.v2` only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactComparand {
    Value(FactValue),
    Fact(FactReference),
}

impl From<FactValue> for FactComparand {
    fn from(value: FactValue) -> Self {
        Self::Value(value)
    }
}

/// #386 CF-4: another fact of the predicate's scope, and the signed integer added to its value.
/// It names no scope of its own: it always reads the predicate's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactReference {
    pub fact_key: String,
    pub offset: i64,
    /// Never valid: the compiler refuses a reference that names a scope (a cross-scope
    /// reference) at `value/scope`. The member is read only so that the refusal can point at it;
    /// a compiled catalog's references hold `None`.
    pub scope: Option<ScopeSelector>,
}

/// The wire form of a [`FactReference`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FactReferenceWire {
    #[serde(rename = "type")]
    kind: FactReferenceTag,
    fact_key: String,
    offset: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope: Option<ScopeSelector>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FactReferenceTag {
    Fact,
}

impl Serialize for FactComparand {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Value(value) => value.serialize(serializer),
            Self::Fact(reference) => FactReferenceWire {
                kind: FactReferenceTag::Fact,
                fact_key: reference.fact_key.clone(),
                offset: reference.offset,
                scope: reference.scope.clone(),
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for FactComparand {
    /// A value whose `type` is `fact` is a reference; every other value is read as a
    /// [`FactValue`], with its refusals as before.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if value.get("type").and_then(serde_json::Value::as_str) == Some(FACT_REFERENCE_TYPE) {
            let wire = FactReferenceWire::deserialize(value)
                .map_err(<D::Error as serde::de::Error>::custom)?;
            Ok(Self::Fact(FactReference {
                fact_key: wire.fact_key,
                offset: wire.offset,
                scope: wire.scope,
            }))
        } else {
            FactValue::deserialize(value)
                .map(Self::Value)
                .map_err(<D::Error as serde::de::Error>::custom)
        }
    }
}

/// #386 CF-5: the configuration-manifest subsystem of a Runtime that reads a pool's `capacity`
/// and a `resource_projection`'s `value` written as a fact reference; a `schedule.json` that
/// writes either names it in `requires`.
pub const POOL_FACT_REFERENCE_SUBSYSTEM: &str = "pool_fact_reference";

/// A pool's `capacity` (#386 CF-5, Alice 10-26: an account's cap is read, never a constant).
///
/// - [`PoolCapacity::Constant`]: a positive integer, written and hashed exactly as before.
/// - [`PoolCapacity::Fact`]: `{"type": "fact", "fact_key": <key>, "offset": <integer>}`, the
///   integer the fact `fact_key` of the pool's own scope holds plus `offset`, read at each
///   evaluation (`actingcommand.scheduling.v2` only). A reading of the pool above it stays as
///   read; regeneration stops at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PoolCapacity {
    Constant(u64),
    Fact(FactReference),
}

impl PoolCapacity {
    /// The constant capacity; `None` for a capacity read from a fact.
    pub fn constant(&self) -> Option<u64> {
        match self {
            Self::Constant(capacity) => Some(*capacity),
            Self::Fact(_) => None,
        }
    }
}

/// What a `resource_projection` predicate compares the pool's projected amount with (#386 CF-5).
///
/// - [`ProjectionComparand::Constant`]: an integer, written and hashed exactly as before.
/// - [`ProjectionComparand::Fact`]: `{"type": "fact", "fact_key": <key>, "offset": <integer>}`,
///   the integer the fact `fact_key` of the pool's scope holds plus `offset`
///   (`actingcommand.scheduling.v2` only), as a `fact` predicate's [`FactComparand::Fact`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionComparand {
    Constant(i64),
    Fact(FactReference),
}

/// The wire form of `reference`.
fn reference_wire(reference: &FactReference) -> FactReferenceWire {
    FactReferenceWire {
        kind: FactReferenceTag::Fact,
        fact_key: reference.fact_key.clone(),
        offset: reference.offset,
        scope: reference.scope.clone(),
    }
}

/// #386 CF-5: a member that is either a fact reference or a number.
enum ReferenceOr<T> {
    Reference(FactReference),
    Other(T),
}

/// #386 CF-5: reads a member whose object with `type` `fact` is a reference; every other value
/// is read as `T`, with its refusals as before.
fn reference_or<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(
    deserializer: D,
) -> Result<ReferenceOr<T>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    if value.get("type").and_then(serde_json::Value::as_str) == Some(FACT_REFERENCE_TYPE) {
        let wire = FactReferenceWire::deserialize(value)
            .map_err(<D::Error as serde::de::Error>::custom)?;
        Ok(ReferenceOr::Reference(FactReference {
            fact_key: wire.fact_key,
            offset: wire.offset,
            scope: wire.scope,
        }))
    } else {
        T::deserialize(value)
            .map(ReferenceOr::Other)
            .map_err(<D::Error as serde::de::Error>::custom)
    }
}

impl Serialize for PoolCapacity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Constant(capacity) => capacity.serialize(serializer),
            Self::Fact(reference) => reference_wire(reference).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PoolCapacity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match reference_or::<D, u64>(deserializer)? {
            ReferenceOr::Reference(reference) => Self::Fact(reference),
            ReferenceOr::Other(capacity) => Self::Constant(capacity),
        })
    }
}

/// SS-2h (register §1.289): the configuration-manifest subsystem of a Runtime that reads a pool's
/// `stop_line` and `hard_line`; a `schedule.json` whose pool writes them names it in `requires`.
pub const POOL_LINES_SUBSYSTEM: &str = "pool_lines";

/// SCHED-C1a (register §1.299): the configuration-manifest subsystem of a Runtime that reads a
/// task's `benefit_fixed_value_milli`; a `schedule.json` whose rule writes `fixed_value_milli` or
/// whose pool writes `valuation_origin` names it in `requires`. The contract names the subsystem
/// after the decision reason it enables, so its spelling is that code's, taken from the registry
/// (a literal outside the registry would repeat a registered name).
pub const BENEFIT_FIXED_VALUE_SUBSYSTEM: &str = PolicyCode::BenefitFixedValue.as_str();

/// #503 FIXV (register §1.550; `contracts/standard-pack-schedule.md`, "`requires`"): the
/// configuration-manifest subsystem of a Runtime that reads a task's `benefit_fixed_value_milli`
/// of any sign and beside a production of a priced or pending pool; a `schedule.json` names it
/// beside [`BENEFIT_FIXED_VALUE_SUBSYSTEM`] when a rule's `fixed_value_milli` is 0 or below, or when
/// a rule with a fixed value writes a production of a pool whose `valuation` is written (a block or
/// the pending marker). No Runtime before 0.12.101 names it, so every such Runtime refuses such a
/// file (`schedule_requires_missing`) and keeps the game's last good rules.
pub const FIXED_VALUE_ANY_SUBSYSTEM: &str = "fixed_value_any";

/// SCHED-C1c (register §1.299): the configuration-manifest subsystem of a Runtime that reads a
/// pool's `trigger_line`; a `schedule.json` whose pool writes it names it in `requires` (beside
/// [`POOL_LINES_SUBSYSTEM`], which its two lines need): a Runtime that names `pool_lines` alone
/// does not read it.
pub const POOL_TRIGGER_LINE_SUBSYSTEM: &str = "pool_trigger_line";

/// Workflow #437 ORD-1a (register §1.352): the configuration-manifest subsystem of a Runtime that
/// reads a task's `max_queue_wait_ms`; a `schedule.json` whose rule writes it names it in
/// `requires`.
pub const QUEUE_WAIT_SUBSYSTEM: &str = "queue_wait";

/// Workflow #437 ORD-1a: the least `max_queue_wait_ms` a task may declare, one minute (the range
/// of `scheduling.task_held.after_ms`).
pub const MIN_QUEUE_WAIT_MS: u64 = 60_000;

/// Workflow #437 ORD-1a: the largest `max_queue_wait_ms` a task may declare, one day.
pub const MAX_QUEUE_WAIT_MS: u64 = 86_400_000;

/// One of a pool's two lines (SS-2h, register §1.289; Alice's ruling 138 and her answers of
/// 11-09 17:37 and 17:42: a stop line above a hard line, given by the model, a person or an
/// agent; the program never computes one): the pool's `stop_line` or `hard_line`; SCHED-C1c
/// (register §1.299): also its `trigger_line`, in the same two forms.
///
/// - [`PoolLine::Fact`]: `{"type": "fact", "fact_key": <key>, "offset": <integer>}`, the integer
///   the fact `fact_key` of the pool's own scope holds plus `offset`, the shape of a capacity read
///   from a fact (`actingcommand.scheduling.v2` only). Naming the pool's capacity fact with a
///   negative offset, the line is the read cap less a margin.
/// - [`PoolLine::Constant`]: an integer in `0..=2^53−1`, the line itself.
///
/// A pool writes both or neither; without them its stop line is its capacity and its hard line 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PoolLine {
    Constant(u64),
    Fact(FactReference),
}

impl Serialize for PoolLine {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Constant(line) => line.serialize(serializer),
            Self::Fact(reference) => reference_wire(reference).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PoolLine {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match reference_or::<D, u64>(deserializer)? {
            ReferenceOr::Reference(reference) => Self::Fact(reference),
            ReferenceOr::Other(line) => Self::Constant(line),
        })
    }
}

impl Serialize for ProjectionComparand {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Constant(value) => value.serialize(serializer),
            Self::Fact(reference) => reference_wire(reference).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for ProjectionComparand {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match reference_or::<D, i64>(deserializer)? {
            ReferenceOr::Reference(reference) => Self::Fact(reference),
            ReferenceOr::Other(value) => Self::Constant(value),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum FactScalar {
    Boolean(bool),
    Integer(i64),
    String(String),
    TimestampMs(u64),
    DurationMs(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskTerminalState {
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolSpec {
    pub id: String,
    pub scope: ScopeSelector,
    /// A positive integer, or (#386 CF-5, `actingcommand.scheduling.v2` only) a fact of the
    /// pool's scope plus an integer offset ([`PoolCapacity`]).
    pub capacity: PoolCapacity,
    pub projection: PoolProjection,
    pub observation: ObservationRef,
    #[serde(default, skip_serializing_if = "PoolValueSource::is_static")]
    pub value_source: PoolValueSource,
    pub group_delay: Option<GroupDelayPolicy>,
    /// What one step of this pool's resource is worth; absent keeps the catalog hash. SS-2b (V2
    /// only): the marker [`PENDING_MARKER`] says the worth is not known yet. Read the declared
    /// block through [`PoolSpec::declared_valuation`].
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "valuation_declaration"
    )]
    pub valuation: Option<ValuationDeclaration>,
    /// SS-2h (register §1.289; V2 only): the pool's stop line ([`PoolLine`]), written with
    /// `hard_line`; absent, the stop line is the pool's capacity and the catalog keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_line: Option<PoolLine>,
    /// SS-2h (register §1.289; V2 only): the pool's hard line ([`PoolLine`]), below the stop line;
    /// absent, it is 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hard_line: Option<PoolLine>,
    /// SCHED-C1c (register §1.299; V2 only): the pool's trigger line ([`PoolLine`]), written only
    /// beside the two lines, at or above the stop line and at most the capacity: the reading at
    /// which a capped episode begins. Absent, it is the capacity and the catalog keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_line: Option<PoolLine>,
    /// #455 B3-P (register §1.522; V2 only): the step and the importance a resource target on the
    /// pool takes when it carries none of its own ([`PoolTargetDefaults`]), written only on a pool
    /// that writes no `valuation`. It makes nothing else of the pool valued. Absent, the catalog
    /// keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_defaults: Option<PoolTargetDefaults>,
    /// #455 SL1 (register §1.540; V2 only): the pool's spending is governed by a line a person may
    /// set ([`PoolSpendLine`]), written only on a pool that writes neither a `valuation` nor
    /// `target_defaults`. A judged task that consumes such a pool is judged with that consumption
    /// costing nothing while no line is set. Absent, the catalog keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_line: Option<PoolSpendLine>,
    /// #455 RR3b (register §1.542; V2 only): a goal's gap on the pool is weighed in two parts
    /// ([`PoolGoalTiers`]): what the recorded characters need by its own importance, what a stored
    /// goal asks beyond that by the goal's importance, bounded. Written beside a `valuation`,
    /// beside `target_defaults` or alone, never beside `spend_line`. Absent, the gap is weighed
    /// whole as before and the catalog keeps its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_tiers: Option<PoolGoalTiers>,
}

/// #455 RR3b (register §1.542; `contracts/scheduling/README.md`, "A goal's gap in two parts"): a
/// pool's `goal_tiers`. A target's gap on the pool, with the holding `c`, the need `N` the records
/// stack and the target's own `T`, is `g_n = max(0, N − c)` and `g_s = max(0, T − max(0, c − N))`;
/// `Γ = min(min(⌊I_n·g_n/S⌋, 1 000 000) + min(⌊I·g_s/S⌋, C), 1 000 000)` over the one step `S`.
/// Both are required; read at every evaluation from the catalog in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolGoalTiers {
    /// `I_n`, the importance of the part of a gap the recorded characters need, in
    /// `1..=1 000 000` (the bound of a target's own `importance_milli`).
    pub need_importance_milli: u64,
    /// `C`, the most the part a stored goal asks beyond the characters' need may weigh, in
    /// `0..=1 000 000` (the bound of a gap weight); 0 says it weighs nothing.
    pub stock_cap_milli: u64,
}

/// #455 SL1 (register §1.540; `contracts/scheduling/README.md`, "A pool whose spending a line
/// governs"): a pool's `spend_line`, the three numbers a line on the pool is read with. All three
/// are required, each within `MAX_CANONICAL_INTEGER`, validated, serialized and hashed. #455 SL3
/// (register §1.559): `price_milli` and `scale` price the pressing of the pool's spenders below a
/// line in effect; `income_floor_milli_per_day` is read by nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolSpendLine {
    /// The milli of value of `scale` units of the pool, in the unit the instance's valuations
    /// weigh in: the full price of the pressing below a line. In `1..=2^53 − 1`.
    pub price_milli: u64,
    /// The amount `price_milli` is the price of, and the shortfall below a line at which the
    /// pressing reaches the full price. In `1..=2^53 − 1`.
    pub scale: u64,
    /// The thousandths of a unit the pool gains each day at the least with nothing spent; 0 says
    /// nothing is sure. In `0..=2^53 − 1`; read for a dated line.
    pub income_floor_milli_per_day: u64,
}

/// #455 B3-P (register §1.522; `contracts/scheduling/README.md`, "A goal's step and importance on
/// a pool without a valuation"): a pool's `target_defaults`, the gap step `S` and the importance `I`
/// a resource target on the pool takes when it carries none of its own, after the target's own and
/// a valuation's (the pool writes none), at every evaluation from the catalog in force. Both are
/// required, within the goal document's bounds of a target's own: `scale` in `1..=2^53 − 1`,
/// `importance_milli` in `1..=1 000 000`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolTargetDefaults {
    /// `S`, the gap step.
    pub scale: u64,
    /// `I`, extra milli per produced step for each missing step `S`.
    pub importance_milli: u64,
}

impl PoolSpec {
    /// The pool's declared valuation block; `None` without one and for a pending valuation.
    pub fn declared_valuation(&self) -> Option<&PoolValuation> {
        match &self.valuation {
            Some(ValuationDeclaration::Declared(valuation)) => Some(valuation),
            Some(ValuationDeclaration::Pending) | None => None,
        }
    }

    /// SS-2b: whether the pool's `valuation` is the marker [`PENDING_MARKER`].
    pub fn valuation_pending(&self) -> bool {
        self.valuation == Some(ValuationDeclaration::Pending)
    }
}

/// A pool's written `valuation` (SS-2b, register §1.225): the block, or the marker
/// [`PENDING_MARKER`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValuationDeclaration {
    Declared(PoolValuation),
    Pending,
}

impl Serialize for ValuationDeclaration {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Declared(valuation) => valuation.serialize(serializer),
            Self::Pending => serializer.serialize_str(PENDING_MARKER),
        }
    }
}

/// A `valuation` member: the block (read as before, so its own refusals keep their codes and
/// places), or the string [`PENDING_MARKER`]. `null` stays what it was, no valuation.
fn valuation_declaration<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ValuationDeclaration>, D::Error> {
    struct DeclarationSeed;

    impl<'de> serde::de::DeserializeSeed<'de> for DeclarationSeed {
        type Value = ValuationDeclaration;

        fn deserialize<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<ValuationDeclaration, D::Error> {
            deserializer.deserialize_any(DeclarationVisitor)
        }
    }

    struct DeclarationVisitor;

    impl<'de> serde::de::Visitor<'de> for DeclarationVisitor {
        type Value = ValuationDeclaration;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(
                formatter,
                "struct PoolValuation or the string \"{PENDING_MARKER}\""
            )
        }

        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<ValuationDeclaration, E> {
            if value == PENDING_MARKER {
                Ok(ValuationDeclaration::Pending)
            } else {
                Err(E::invalid_value(serde::de::Unexpected::Str(value), &self))
            }
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            map: A,
        ) -> Result<ValuationDeclaration, A::Error> {
            PoolValuation::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                .map(ValuationDeclaration::Declared)
        }
    }

    struct OptionVisitor;

    impl<'de> serde::de::Visitor<'de> for OptionVisitor {
        type Value = Option<ValuationDeclaration>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(
                formatter,
                "struct PoolValuation or the string \"{PENDING_MARKER}\""
            )
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            serde::de::DeserializeSeed::deserialize(DeclarationSeed, deserializer).map(Some)
        }
    }

    deserializer.deserialize_option(OptionVisitor)
}

/// A pool's resource valuation declaration (Workflow #335 S2a). The resource kind is the
/// pool id; `name` and `unit` are display text only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolValuation {
    pub name: String,
    pub unit: String,
    /// Measuring step: the resource amount one weight applies to.
    pub scale: u64,
    /// Standing weight in milli for each produced step.
    pub base_weight_milli: u32,
    /// Shortfall conversion; absent means a resource target must carry its own importance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<PoolValuationGap>,
}

/// How a shortfall against a resource target converts into extra weight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolValuationGap {
    pub rule: ValuationGapRule,
    /// Extra milli for each produced step per missing step of shortfall.
    pub weight_milli: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValuationGapRule {
    /// The target is to hold at least an amount.
    ShortfallLinear,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PoolValueSource {
    #[default]
    StaticSnapshot,
    LedgerFact {
        minimum_confidence_milli: u16,
    },
}

impl PoolValueSource {
    pub fn is_static(&self) -> bool {
        matches!(self, Self::StaticSnapshot)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum PoolProjection {
    Regenerating(RegenProjection),
    NonRegenerating { kind: NonRegeneratingProjectionKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NonRegeneratingProjectionKind {
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegenProjection {
    pub amount: u64,
    pub per_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ObservationRef {
    Fact {
        fact_key: String,
    },
    Outcome {
        task_id: String,
        outcome_key: String,
    },
    /// #455 P1 (register §1.504; `contracts/scheduling/README.md`, "A pool read from rows of a
    /// list"; `actingcommand.scheduling.v2` only, with a `ledger_fact` value source): the pool's
    /// inventory is the sum, over `rows`, of the integer `value_column` holds in the row of the
    /// list reading `fact_key` (a key under `inventory.list.`) whose `key_column` is the row's
    /// `key`, times its `factor`. The kind is [`POOL_LIST_ROWS_KIND`]. The host computes that sum
    /// before each evaluation from a later slice on; until then no evaluation is given one, and a
    /// pool of this kind has no reading.
    ListRows {
        fact_key: String,
        key_column: String,
        value_column: String,
        rows: Vec<PoolListRow>,
    },
}

/// #455 P1 (register §1.504): one row a `list_rows` observation reads: the list's row whose key
/// column holds `key`, its value column counted `factor` times.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolListRow {
    pub key: String,
    pub factor: u64,
}

/// #455 P1 (register §1.504): the `kind` of [`ObservationRef::ListRows`], as written.
pub const POOL_LIST_ROWS_KIND: &str = "list_rows";

/// #455 P1: the most rows one `list_rows` observation names (at least one).
pub const MAX_POOL_LIST_ROWS: usize = 64;

/// #455 P1: the largest `factor` of one row of a `list_rows` observation (the least is 1).
pub const MAX_POOL_LIST_ROW_FACTOR: u64 = 1_000_000;

/// #455 P1 (register §1.504): the configuration-manifest subsystem of a Runtime that reads a pool
/// whose observation is `list_rows`; a `schedule.json` whose pool writes one names it in
/// `requires`. No Runtime of 0.12.78 names it, so every Runtime of that version refuses such a
/// file (`schedule_requires_missing`) and keeps the game's last good rules.
pub const POOL_LIST_ROWS_SUBSYSTEM: &str = "pool_list_rows";

/// #455 B3-P (register §1.522; `contracts/standard-pack-schedule.md`, "`requires`"): the
/// configuration-manifest subsystem of a Runtime that reads a pool's `target_defaults`; a
/// `schedule.json` whose pool writes it names it in `requires`. No Runtime of 0.12.81 names it, so
/// every Runtime of that version refuses such a file (`schedule_requires_missing`) and keeps the
/// game's last good rules.
pub const POOL_TARGET_DEFAULTS_SUBSYSTEM: &str = "pool_target_defaults";

/// #455 SL1 (register §1.540; `contracts/standard-pack-schedule.md`, "`requires`"): the
/// configuration-manifest subsystem of a Runtime that reads a pool's `spend_line`; a
/// `schedule.json` whose pool writes it names it in `requires`. No Runtime of 0.12.96 names it, so
/// every Runtime of that version refuses such a file (`schedule_requires_missing`) and keeps the
/// game's last good rules.
pub const POOL_SPEND_LINE_SUBSYSTEM: &str = "pool_spend_line";

/// #455 RR3b (register §1.542; `contracts/standard-pack-schedule.md`, "`requires`"): the
/// configuration-manifest subsystem of a Runtime that reads a pool's `goal_tiers`; a
/// `schedule.json` whose pool writes it names it in `requires`. No Runtime of 0.12.97 names it, so
/// every Runtime of that version refuses such a file (`schedule_requires_missing`) and keeps the
/// game's last good rules.
pub const POOL_GOAL_TIERS_SUBSYSTEM: &str = "pool_goal_tiers";

/// Workflow #477 CV-2 (register §1.508; `contracts/standard-pack-schedule.md`, "`requires`"): the
/// configuration-manifest subsystem of a Runtime whose composer takes a game root's business part
/// from its version 2 `pack-catalog.json`; a `schedule.json` that names it writes none of its
/// rules' business members, and the composer takes each rule's from the catalog. No Runtime of
/// 0.12.79 names it, so every Runtime of that version refuses such a file
/// (`schedule_requires_missing`) and keeps the game's last good rules.
pub const CATALOG_BUSINESS_SUBSYSTEM: &str = "catalog_business";

/// Workflow #500 SV-2 (register §1.511; `contracts/standard-pack-schedule.md`, "A rule's variable
/// values"): the configuration-manifest subsystem of a Runtime that hands a dispatch of a rule the
/// values the rule carries for its package's variables (its `variables`), holds back a rule whose
/// value differs from the one set on the application, and reads the composed task's `variables`;
/// a `schedule.json` any of whose rules carries `variables` names it in `requires`. No Runtime of
/// 0.12.80 names it, so every Runtime of that version refuses such a file
/// (`schedule_requires_missing`) and keeps the game's last good rules.
pub const RULE_VARIABLES_SUBSYSTEM: &str = "rule_variables";

/// Workflow #500 SV-2 (register §1.511): the most values a task's `variables` carries, as many as a
/// package declares variables.
pub const MAX_TASK_VARIABLES: usize = actingcommand_contract::MAX_PACKAGE_VARIABLES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupDelayPolicy {
    pub minimum_delay_ms: u64,
    pub maximum_delay_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityProfile {
    pub id: String,
    pub scope: ScopeSelector,
    pub windows: Vec<ActivityWindow>,
    /// SS-3 (register §1.212): the three activity run-count bounds are each optional in an
    /// `actingcommand.scheduling.v2` document and required in V1; an absent one is no dimension
    /// (see [`LoopBudget`]) and serializes as nothing at all. An explicit `null` is refused
    /// (`type_mismatch`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub daily_budget: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub max_window_iterations: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "written_bound"
    )]
    pub session_max_ms: Option<u64>,
    pub detection_budget: DetectionBudget,
    pub minimum_interval_ms: u64,
    pub maximum_interval_ms: u64,
    pub seed_source: SeedSource,
    pub resample_policy: ResamplePolicy,
    pub importance_milli: u16,
    pub goals: Vec<GoalTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetectionBudget {
    pub window_dispatch_limit: u32,
    pub window_runtime_ms: u64,
    pub expected_duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityWindow {
    pub weekdays: Vec<u8>,
    pub utc_offset_minutes: i16,
    pub start_minute_of_day: u16,
    pub end_minute_of_day: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedSource {
    Ledger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResamplePolicy {
    SameRoundStable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalTarget {
    pub id: String,
    pub metric: MetricRef,
    pub target: i64,
    pub deadline_unix_ms: u64,
    pub strategic_weight_milli: u16,
    pub best_effort: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MetricRef {
    Fact {
        fact_key: String,
    },
    Pool {
        pool_id: String,
    },
    Outcome {
        task_id: String,
        outcome_key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineEvent {
    pub id: String,
    pub scope: ScopeSelector,
    pub event_kind: TimelineEventKind,
    pub schedule: ClockSchedule,
    pub duration_ms: u64,
    pub invalidates_fact_prefixes: Vec<String>,
    /// Workflow #411 P19 (`actingcommand.scheduling.v2` only, optional): the key prefixes this
    /// event does not invalidate, each below one of its `invalidates_fact_prefixes`. A key that
    /// starts with one of them keeps its observation through the event's occurrences and expires
    /// only by its own expiry. Absent, it serializes as nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excludes_fact_prefixes: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_timeline_validity"
    )]
    pub validity: Option<TimelineValidity>,
}

impl TimelineEvent {
    /// Workflow #411 P19: whether an occurrence of this event invalidates the observation of
    /// `key`: the key starts with one of `invalidates_fact_prefixes` and with none of
    /// `excludes_fact_prefixes`.
    pub fn invalidates_key(&self, key: &str) -> bool {
        self.invalidates_either_key(key, None)
    }

    /// #503 RST-C (0.12.107; register §1.568; `contracts/scheduling/README.md`, "Reset exclusions
    /// and the task's own last result"): whether an occurrence of this event invalidates the
    /// observation known by `key` and, when given, by `file_key` too (an instance copy's outcome or
    /// settled run, keyed by the file's id): one of `invalidates_fact_prefixes` is a prefix of
    /// either key and none of `excludes_fact_prefixes` is a prefix of either. Without `file_key`
    /// this is [`TimelineEvent::invalidates_key`].
    pub(crate) fn invalidates_either_key(&self, key: &str, file_key: Option<&str>) -> bool {
        let below = |prefix: &str| {
            key.starts_with(prefix) || file_key.is_some_and(|form| form.starts_with(prefix))
        };
        self.invalidates_fact_prefixes
            .iter()
            .map(String::as_str)
            .any(below)
            && !self
                .excludes_fact_prefixes
                .iter()
                .flatten()
                .map(String::as_str)
                .any(below)
    }
}

/// Workflow #411 P19: the configuration-manifest subsystem of a Runtime whose timeline events
/// read `excludes_fact_prefixes` and whose resets keep a task's own last result for its own
/// edges. A `schedule.json` whose event writes the member names it in `requires`; one that relies
/// on a reset keeping the task's own last result names it too.
pub const RESET_EXCLUSIONS_SUBSYSTEM: &str = "reset_exclusions";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineValidity {
    pub from_unix_ms: u64,
    #[serde(deserialize_with = "deserialize_required_nullable")]
    pub until_unix_ms: RequiredNullable<u64>,
}

fn deserialize_timeline_validity<'de, D>(
    deserializer: D,
) -> Result<Option<TimelineValidity>, D::Error>
where
    D: Deserializer<'de>,
{
    TimelineValidity::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineEventKind {
    Reset,
    Maintenance,
    Activity,
    Deadline,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bundle() -> CatalogBundle {
        CatalogBundle {
            tasks: serde_json::from_str(include_str!(
                "../../../contracts/scheduling/examples/catalog-a/tasks.json"
            ))
            .expect("tasks example"),
            pools: serde_json::from_str(include_str!(
                "../../../contracts/scheduling/examples/catalog-a/pools.json"
            ))
            .expect("pools example"),
            activity: serde_json::from_str(include_str!(
                "../../../contracts/scheduling/examples/catalog-a/activity.json"
            ))
            .expect("activity example"),
            timeline: serde_json::from_str(include_str!(
                "../../../contracts/scheduling/examples/catalog-a/timeline.json"
            ))
            .expect("timeline example"),
        }
    }

    #[test]
    fn neutral_examples_share_one_frozen_descriptor() {
        let bundle = sample_bundle();
        assert!(bundle.descriptors_match());
        assert_eq!(bundle.tasks.tasks.len(), 1);
        assert_eq!(bundle.pools.pools.len(), 1);
        assert_eq!(bundle.activity.profiles.len(), 2);
        assert_eq!(bundle.timeline.events.len(), 1);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let mut value: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/scheduling/examples/catalog-a/tasks.json"
        ))
        .expect("tasks JSON");
        value["unexpected"] = serde_json::json!(true);
        let error = serde_json::from_value::<TasksDocument>(value)
            .expect_err("unknown top-level field must fail");
        assert!(error.to_string().contains("unknown field"));
    }

    #[test]
    fn descriptor_mismatch_is_visible() {
        let mut bundle = sample_bundle();
        bundle.timeline.catalog.catalog_version += 1;
        assert!(!bundle.descriptors_match());
    }

    #[test]
    fn nullable_override_fields_must_be_present() {
        let mut value: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/scheduling/examples/catalog-a/tasks.json"
        ))
        .expect("tasks JSON");
        value["tasks"][0]["instance_overrides"][0]
            .as_object_mut()
            .expect("override object")
            .remove("load_profile");

        let error = serde_json::from_value::<TasksDocument>(value)
            .expect_err("missing nullable override field must fail");
        assert!(error.to_string().contains("load_profile"));
    }

    #[test]
    fn diagnostic_contract_round_trips() {
        let diagnostic = CatalogDiagnostic {
            code: CatalogDiagnosticCode::DanglingReference,
            severity: DiagnosticSeverity::Error,
            json_path: "/tasks/0/produces/0/pool_id".to_owned(),
            source: SourceLocation {
                document: SchedulingDocumentKind::Tasks,
                source_uri: "memory://fixture/tasks.json".to_owned(),
                line: 12,
                column: 17,
            },
            reason: "referenced pool does not exist".to_owned(),
            schema_version: RequiredNullable(Some(SCHEDULING_SCHEMA_VERSION.to_owned())),
            catalog_id: RequiredNullable(Some("fixture.catalog-a".to_owned())),
            catalog_version: RequiredNullable(Some(1)),
        };

        let encoded = serde_json::to_vec(&diagnostic).expect("serialize diagnostic");
        let decoded: CatalogDiagnostic =
            serde_json::from_slice(&encoded).expect("deserialize diagnostic");
        assert_eq!(decoded, diagnostic);
    }

    /// The published V1 scheduling schemas, by file name.
    const PUBLISHED_V1_SCHEMAS: [(&str, &str); 6] = [
        (
            "common.schema.json",
            include_str!("../../../contracts/scheduling/common.schema.json"),
        ),
        (
            "tasks.schema.json",
            include_str!("../../../contracts/scheduling/tasks.schema.json"),
        ),
        (
            "pools.schema.json",
            include_str!("../../../contracts/scheduling/pools.schema.json"),
        ),
        (
            "activity.schema.json",
            include_str!("../../../contracts/scheduling/activity.schema.json"),
        ),
        (
            "timeline.schema.json",
            include_str!("../../../contracts/scheduling/timeline.schema.json"),
        ),
        (
            "diagnostic.schema.json",
            include_str!("../../../contracts/scheduling/diagnostic.schema.json"),
        ),
    ];

    /// The five published V2 scheduling schemas, by file name.
    const PUBLISHED_V2_SCHEMAS: [(&str, &str); 5] = [
        (
            "common.schema.json",
            include_str!("../../../contracts/scheduling/v2/common.schema.json"),
        ),
        (
            "tasks.schema.json",
            include_str!("../../../contracts/scheduling/v2/tasks.schema.json"),
        ),
        (
            "pools.schema.json",
            include_str!("../../../contracts/scheduling/v2/pools.schema.json"),
        ),
        (
            "activity.schema.json",
            include_str!("../../../contracts/scheduling/v2/activity.schema.json"),
        ),
        (
            "timeline.schema.json",
            include_str!("../../../contracts/scheduling/v2/timeline.schema.json"),
        ),
    ];

    /// Each published schema set as (version, file name -> parsed document).
    fn published_schema_sets() -> [(&'static str, BTreeMap<&'static str, serde_json::Value>); 2] {
        fn parse(
            set: &str,
            schemas: &[(&'static str, &'static str)],
        ) -> BTreeMap<&'static str, serde_json::Value> {
            schemas
                .iter()
                .map(|(name, text)| {
                    let schema =
                        serde_json::from_str::<serde_json::Value>(text).unwrap_or_else(|error| {
                            panic!("{set}/{name} is not a JSON document: {error}")
                        });
                    (*name, schema)
                })
                .collect()
        }
        [
            ("v1", parse("v1", &PUBLISHED_V1_SCHEMAS)),
            ("v2", parse("v2", &PUBLISHED_V2_SCHEMAS)),
        ]
    }

    #[test]
    fn published_schemas_are_valid_json_documents() {
        fn collect_references<'a>(value: &'a serde_json::Value, references: &mut Vec<&'a str>) {
            match value {
                serde_json::Value::Object(fields) => {
                    for (key, child) in fields {
                        if key == "$ref" {
                            references.push(child.as_str().expect("$ref is a string"));
                        } else {
                            collect_references(child, references);
                        }
                    }
                }
                serde_json::Value::Array(items) => {
                    for child in items {
                        collect_references(child, references);
                    }
                }
                _ => {}
            }
        }

        for (set, schemas) in published_schema_sets() {
            let mut resolved = 0;
            for (name, schema) in &schemas {
                assert!(schema.is_object(), "{set}/{name} is not a schema object");
                let mut references = Vec::new();
                collect_references(schema, &mut references);
                for reference in references {
                    let (document, pointer) = reference.split_once('#').unwrap_or_else(|| {
                        panic!("{set}/{name}: $ref {reference} has no fragment")
                    });
                    let target = if document.is_empty() {
                        *name
                    } else {
                        document.strip_prefix("./").unwrap_or_else(|| {
                            panic!("{set}/{name}: $ref {reference} leaves the schema directory")
                        })
                    };
                    let target_schema = schemas.get(target).unwrap_or_else(|| {
                        panic!(
                            "{set}/{name}: $ref {reference} names a document outside the {set} set"
                        )
                    });
                    assert!(
                        target_schema.pointer(pointer).is_some(),
                        "{set}/{name}: $ref {reference} does not resolve"
                    );
                    resolved += 1;
                }
            }
            assert!(resolved > 0, "{set}: the published schemas hold no $ref");
        }
    }

    #[test]
    fn published_integer_schemas_are_bounded_to_jcs_safe_values() {
        fn verify(value: &serde_json::Value, path: &str) {
            match value {
                serde_json::Value::Object(fields) => {
                    let integer_type = fields.get("type").is_some_and(|kind| {
                        kind.as_str() == Some("integer")
                            || kind
                                .as_array()
                                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "integer"))
                    });
                    if integer_type {
                        let minimum = fields
                            .get("minimum")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or_else(|| panic!("integer minimum missing at {path}"));
                        let maximum = fields
                            .get("maximum")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or_else(|| panic!("integer maximum missing at {path}"));
                        assert!(
                            minimum >= MIN_CANONICAL_INTEGER && maximum <= MAX_CANONICAL_INTEGER,
                            "integer bounds exceed JCS safe range at {path}"
                        );
                    }
                    for (key, child) in fields {
                        verify(child, &format!("{path}/{key}"));
                    }
                }
                serde_json::Value::Array(items) => {
                    for (index, child) in items.iter().enumerate() {
                        verify(child, &format!("{path}/{index}"));
                    }
                }
                _ => {}
            }
        }

        for (set, schemas) in published_schema_sets() {
            for (name, schema) in &schemas {
                verify(schema, &format!("{set}/{name}"));
            }
        }
    }

    /// #477 CK-1: the `kind` of each variant of [`ClockSchedule`], in its order, as it is written.
    fn clock_schedule_kinds() -> Vec<serde_json::Value> {
        let source = ClockSource::Local;
        [
            ClockSchedule::Interval {
                clock_source: source.clone(),
                every_ms: 1,
                anchor_ms: 0,
            },
            ClockSchedule::At {
                clock_source: source.clone(),
                at_ms: 0,
            },
            ClockSchedule::Daily {
                clock_source: source.clone(),
                minutes_of_day: vec![0],
            },
            ClockSchedule::Weekly {
                clock_source: source.clone(),
                weekday: 1,
                minute_of_day: 0,
            },
            ClockSchedule::Monthly {
                clock_source: source,
                day_of_month: 1,
                minute_of_day: 0,
            },
        ]
        .iter()
        .map(|schedule| {
            serde_json::to_value(schedule).expect("a clock schedule serializes")["kind"].clone()
        })
        .collect()
    }

    #[test]
    fn published_schema_bounds_match_compiler_constants() {
        let [(_, v1), (_, v2)] = published_schema_sets();
        for (set, schemas) in [("v1", &v1), ("v2", &v2)] {
            let tasks = &schemas["tasks.schema.json"];
            let activity = &schemas["activity.schema.json"];
            let pools = &schemas["pools.schema.json"];
            let common = &schemas["common.schema.json"];

            assert_eq!(
                tasks["$defs"]["loopBudget"]["properties"]["daily_limit"]["minimum"], 1,
                "{set}"
            );
            assert_eq!(
                tasks["$defs"]["loopBudget"]["properties"]["daily_limit"]["maximum"],
                MAX_BUDGET_COUNT,
                "{set}"
            );
            assert_eq!(
                activity["$defs"]["profile"]["properties"]["daily_budget"]["minimum"], 1,
                "{set}"
            );
            assert_eq!(
                activity["$defs"]["profile"]["properties"]["daily_budget"]["maximum"],
                MAX_BUDGET_COUNT,
                "{set}"
            );
            let projections = pools["$defs"]["pool"]["properties"]["projection"]["oneOf"]
                .as_array()
                .expect("pool projection variants");
            assert_eq!(projections.len(), 2, "{set}");
            for field in ["amount", "per_ms"] {
                assert_eq!(projections[0]["properties"][field]["minimum"], 1, "{set}");
            }
            assert_eq!(
                projections[1]["properties"]["kind"]["const"], "none",
                "{set}"
            );
            for projection in projections {
                assert_eq!(projection["additionalProperties"], false, "{set}");
            }
            let fact = common["$defs"]["predicate"]["oneOf"]
                .as_array()
                .expect("predicate variants")
                .iter()
                .find(|variant| variant["properties"]["kind"]["const"] == "fact")
                .unwrap_or_else(|| panic!("{set}: fact predicate"));
            assert_eq!(fact["properties"]["max_age_ms"]["minimum"], 1, "{set}");
            assert_eq!(
                fact["properties"]["max_age_ms"]["maximum"], MAX_FACT_MAX_AGE_MS,
                "{set}"
            );
            let schedules = common["$defs"]["clockSchedule"]["oneOf"]
                .as_array()
                .expect("clock schedule variants");
            assert_eq!(
                schedules[0]["properties"]["clock_source"]["$ref"], "#/$defs/clockSource",
                "{set}"
            );
            for schedule in &schedules[1..] {
                assert_eq!(
                    schedule["properties"]["clock_source"]["$ref"], "#/$defs/wallClockSource",
                    "{set}"
                );
            }
            // #477 CK-1 (register §1.510): the published kinds are the enum's, in its order, and
            // the monthly kind's members and bounds are the compiler's.
            let kinds = schedules
                .iter()
                .map(|schedule| schedule["properties"]["kind"]["const"].clone())
                .collect::<Vec<_>>();
            assert_eq!(kinds, clock_schedule_kinds(), "{set}");
            let monthly = &schedules[4];
            assert_eq!(
                monthly["required"],
                serde_json::json!(["kind", "clock_source", "day_of_month", "minute_of_day"]),
                "{set}"
            );
            assert_eq!(monthly["additionalProperties"], false, "{set}");
            let day_of_month = &monthly["properties"]["day_of_month"];
            assert_eq!(day_of_month["minimum"], 1, "{set}");
            assert_eq!(day_of_month["maximum"], MAX_CLOCK_DAY_OF_MONTH, "{set}");
            let minute_of_day = &monthly["properties"]["minute_of_day"];
            assert_eq!(minute_of_day["minimum"], 0, "{set}");
            assert_eq!(minute_of_day["maximum"], 1439, "{set}");
            for variant in [1, 2] {
                let properties = &common["$defs"]["clockSource"]["oneOf"][variant]["properties"];
                assert_eq!(
                    properties["utc_offset_minutes"]["minimum"], MIN_UTC_OFFSET_MINUTES,
                    "{set}"
                );
                assert_eq!(
                    properties["utc_offset_minutes"]["maximum"], MAX_UTC_OFFSET_MINUTES,
                    "{set}"
                );
                assert_eq!(
                    properties["dst_offset_minutes"]["minimum"], MIN_DST_OFFSET_MINUTES,
                    "{set}"
                );
                assert_eq!(
                    properties["dst_offset_minutes"]["maximum"], MAX_DST_OFFSET_MINUTES,
                    "{set}"
                );
            }
        }

        // V2 alone bounds the timeline validity interval: unsigned Unix milliseconds that the
        // compiler admits only as canonical safe integers.
        let validity =
            &v2["timeline.schema.json"]["$defs"]["event"]["properties"]["validity"]["properties"];
        for field in ["from_unix_ms", "until_unix_ms"] {
            assert_eq!(validity[field]["minimum"], 0, "v2 {field}");
            assert_eq!(
                validity[field]["maximum"], MAX_CANONICAL_INTEGER,
                "v2 {field}"
            );
        }

        // Workflow #361 R7, row R7-T9: V2 alone carries a clock's `missed`, and its grace bounds
        // are the compiler's.
        let clock = |schemas: &BTreeMap<&str, serde_json::Value>| {
            schemas["common.schema.json"]["$defs"]["predicate"]["oneOf"]
                .as_array()
                .expect("predicate variants")
                .iter()
                .find(|variant| variant["properties"]["kind"]["const"] == "clock")
                .cloned()
                .expect("the clock predicate")
        };
        assert!(clock(&v1)["properties"].get("missed").is_none());
        assert_eq!(
            clock(&v2)["properties"]["missed"]["$ref"],
            "#/$defs/missedSlotRule"
        );
        let grace = &v2["common.schema.json"]["$defs"]["missedSlotRule"]["properties"]["grace_ms"];
        assert_eq!(grace["minimum"], MIN_MISSED_GRACE_MS);
        assert_eq!(grace["maximum"], MAX_MISSED_GRACE_MS);

        // Workflow #372 K5, row K5-T9: V2 alone carries a task's `continues_from`, and its bounds
        // (minItems 1, maxItems 8) are the compiler's.
        let task = |schemas: &BTreeMap<&str, serde_json::Value>| {
            schemas["tasks.schema.json"]["$defs"]["task"]["properties"].clone()
        };
        assert!(task(&v1).get("continues_from").is_none());
        let continues_from = &task(&v2)["continues_from"];
        assert_eq!(continues_from["minItems"], 1);
        assert_eq!(continues_from["maxItems"], 8);
        assert_eq!(continues_from["maxItems"], MAX_CONTINUED_TASK_IDS);

        // #503 FIXV (register §1.550): V2 alone carries a task's `benefit_fixed_value_milli`, an
        // integer of either sign, and its bounds are the ones the compiler holds it to.
        assert!(task(&v1).get("benefit_fixed_value_milli").is_none());
        let fixed_value = &task(&v2)["benefit_fixed_value_milli"];
        assert_eq!(fixed_value["type"], "integer");
        assert_eq!(fixed_value["minimum"], MIN_CANONICAL_INTEGER);
        assert_eq!(fixed_value["maximum"], MAX_CANONICAL_INTEGER);
    }
}
