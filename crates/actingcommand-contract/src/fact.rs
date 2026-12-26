// SPDX-License-Identifier: AGPL-3.0-only

//! Typed instance, server, and game facts projected from the GlobalLedger.

use crate::codes::SanitizationCode;
use crate::{EventId, EventType, ProjectedArtifactReference, SanitizationError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const MAX_FACT_KEY_BYTES: usize = 192;
const MAX_FACT_TEXT_BYTES: usize = 1_024;
/// The records of one observation, of an `InstanceFactSnapshot` and of an `InstanceFactView`.
/// Workflow #498 FACT-CAP: the instance fact store's per-scope bounds add up to it, so that no
/// instance's facts, its own with its server's and its game's, outgrow one snapshot.
pub const MAX_FACT_RECORDS: usize = 256;
/// Workflow #428 S168-LB1a (since 0.12.55; `contracts/instance-fact-store.md`, "List reading
/// facts", "Row bound"): the rows of one `record_list` fact, a bound of its own apart from
/// `MAX_FACT_RECORDS`, checked by every reader of a record (`FactValue::validate`). It is the
/// format's, not a configuration key: a configured value would let one build write a record that
/// another refuses.
pub const MAX_FACT_RECORD_LIST_ROWS: usize = 1_024;
const MAX_FACT_RECORD_FIELDS: usize = 64;
const MAX_INVALIDATION_EVENTS: usize = 32;
pub const MIN_FACT_TTL_MS: u64 = 1;
pub const MAX_FACT_TTL_MS: u64 = 31_536_000_000;
pub const MAX_FACT_OBSERVATION_BYTES: usize = 512 * 1024;
/// A manual priority offset fact (Workflow #308 slice 4a-2) is keyed
/// `session.task.<task_id>.priority_offset` and holds the offset in milli as an integer.
pub const PRIORITY_OFFSET_KEY_PREFIX: &str = "session.task.";
pub const PRIORITY_OFFSET_KEY_SUFFIX: &str = ".priority_offset";
/// An instance's resource target policy (Workflow #308 RT-S1a): one instance-scoped inline
/// record-list fact under this key, written only by `ApplyResourceTargets`; an ordinary fact
/// publication or a configured or caller-supplied fact of this key is refused.
pub const RESOURCE_TARGETS_FACT_KEY: &str = "session.resource_targets";
/// Workflow #455 RR2 (`contracts/instance-fact-store.md`, "Goal records facts"): an instance's
/// stored records of the `records` entries of its game root's `goals.json`, one instance-scoped
/// inline record-list fact, written only by the goal edit (`EditGoal`); an ordinary fact
/// publication or a configured or caller-supplied fact of this key is refused, as one of
/// [`RESOURCE_TARGETS_FACT_KEY`] is.
pub const GOAL_RECORDS_FACT_KEY: &str = "session.goal_records";
/// Workflow #522 BOOK-B1 (`contracts/instance-fact-store.md`, "Resource book facts"): an
/// instance's resource book, one instance-scoped inline record-list fact that only the Runtime's
/// own write of the book publishes; any other publication of the key is refused
/// (`resource_book_key_reserved`), and the scheduler's projection leaves it out. The format of its
/// rows is [`ResourceBook`]'s.
pub const RESOURCE_BOOK_FACT_KEY: &str = "session.book";
/// Workflow #411 B15 R6: the instance's remedy choices (`contracts/instance-fact-store.md`,
/// "Remedy choice facts"), one inline record-list fact per scope (instance or game; never
/// server, whose id is not game-qualified), written by a person or an agent and checked by the
/// Runtime's write rule.
pub const REMEDY_CHOICES_FACT_KEY: &str = "session.remedy.choices";
/// Workflow #411 B15 R6: the prefix of a remedy choice record's `source_snapshot_id`.
pub const REMEDY_CHOICES_SNAPSHOT_PREFIX: &str = "remedy-choices:";
/// Workflow #429 R-8 (`contracts/instance-fact-store.md`, "Pack schedule facts"; SR-11): one
/// scope's pack schedule, one inline record-list fact per scope (instance, server or game), whose
/// rows say during which periods a task package may be scheduled; written by a person, an agent or
/// the operator and checked by the Runtime's row rule.
pub const PACK_SCHEDULE_FACT_KEY: &str = "session.pack.schedule";
/// Workflow #392 DA-A (`contracts/instance-fact-store.md`, "Display facts"): an instance's device
/// frame as the Runtime records it, one `record_list` row `{width, height}`. Workflow #392 DA-5cd:
/// the Lab's `record start` reads it to learn the instance's display.
pub const DISPLAY_FRAME_EXTENT_FACT_KEY: &str = "display.frame_extent";

/// The `<task_id>` of a `session.task.<task_id>.priority_offset` key; `None` for any other key.
/// The task identifier's own charset is checked by the Runtime when the offset is published.
pub fn priority_offset_task_id(key: &str) -> Option<&str> {
    key.strip_prefix(PRIORITY_OFFSET_KEY_PREFIX)?
        .strip_suffix(PRIORITY_OFFSET_KEY_SUFFIX)
        .filter(|task_id| !task_id.is_empty())
}

/// The priority offset fact key of one task.
pub fn priority_offset_fact_key(task_id: &str) -> String {
    format!("{PRIORITY_OFFSET_KEY_PREFIX}{task_id}{PRIORITY_OFFSET_KEY_SUFFIX}")
}

/// Workflow #389 section 2.6: the static family of a fact key, read from the key's spelling alone.
/// A `PublishFact` or `PublishFacts` request belongs to the interface block of its keys'
/// family (`FactKeyFamily::interface_class`); `RuntimeRequest::validate` already refuses an
/// observation that mixes keys of two families (`fact_origin_mixed`). The scheduling rules'
/// pack schedule family (SR-11) joined it with Workflow #429 R-8; the feature lock family (SR-5a)
/// joins it with its slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FactKeyFamily {
    /// `session.task.<task_id>.priority_offset`, a manual priority offset.
    PriorityOffset,
    /// Workflow #411 B15 R6: `session.remedy.choices`, an instance's remedy choices.
    RemedyChoices,
    /// Workflow #429 R-8: `session.pack.schedule`, a scope's pack schedule (SR-11).
    PackSchedule,
    /// Every other key: the instance information an agent or a person writes.
    InstanceInformation,
}

impl FactKeyFamily {
    /// Whether the family takes the origin exception: its `fact.published` event keeps the
    /// writer's origin. Until Workflow #434 LAB-6S1b it also let a person (`(user, ui)`) or the
    /// operator (`(cli, cli)`) write the family besides an agent (`(agent, adapter)`); since then
    /// `RuntimeRequest::validate` takes every family from every client envelope.
    pub const fn takes_origin_exception(self) -> bool {
        matches!(
            self,
            Self::PriorityOffset | Self::RemedyChoices | Self::PackSchedule
        )
    }
}

/// The family of one fact key (Workflow #389 section 2.6).
pub fn fact_key_family(key: &str) -> FactKeyFamily {
    if priority_offset_task_id(key).is_some() {
        FactKeyFamily::PriorityOffset
    } else if key == REMEDY_CHOICES_FACT_KEY {
        FactKeyFamily::RemedyChoices
    } else if key == PACK_SCHEDULE_FACT_KEY {
        FactKeyFamily::PackSchedule
    } else {
        FactKeyFamily::InstanceInformation
    }
}

/// Workflow #411 B15 R6 (model-b15 §5.1): the `source_snapshot_id` of a remedy choice record,
/// `remedy-choices:<sha256 hex>` over its scope, its rows (each row's members in key order, the
/// rows in the order given) and its observation time, so every write, the same rows included,
/// is a new version.
pub fn remedy_choices_snapshot_id(
    scope: &FactScope,
    rows: &[BTreeMap<String, FactScalar>],
    observed_at_unix_ms: u64,
) -> Result<String, SanitizationError> {
    Ok(format!(
        "{REMEDY_CHOICES_SNAPSHOT_PREFIX}{}",
        remedy_choices_digest(scope, rows, observed_at_unix_ms)?
    ))
}

fn remedy_choices_digest(
    scope: &FactScope,
    rows: &[BTreeMap<String, FactScalar>],
    observed_at_unix_ms: u64,
) -> Result<String, SanitizationError> {
    use sha2::{Digest, Sha256};
    let identity = serde_json::to_vec(&(scope, rows, observed_at_unix_ms)).map_err(|_| {
        SanitizationError::new(SanitizationCode::InvalidFactRecord, "remedy_choices")
    })?;
    Ok(format!("{:x}", Sha256::digest(identity)))
}

/// Workflow #375 R5c: the `source_detector` prefix of a resource reading the Runtime took.
pub const RESOURCE_READING_DETECTOR_PREFIX: &str = "resource_reading:";

/// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings"): the key prefix of a
/// list reading's `record_list` fact. Only the host writes under it, and only a list reading: a
/// client's publication of such a key and a reading mark's key under it are refused.
pub const LIST_READING_KEY_PREFIX: &str = "inventory.list.";

/// Workflow #428 S168-4: the `source_detector` prefix of a list reading the Runtime took,
/// `list_reading:<entry task id>/<operation id>`.
pub const LIST_READING_DETECTOR_PREFIX: &str = "list_reading:";

/// Workflow #428 S168-4: whether `key` lies under the list readings' reserved prefix.
pub fn is_list_reading_key(key: &str) -> bool {
    key.starts_with(LIST_READING_KEY_PREFIX)
}

/// Workflow #428 S168-4: the `source_snapshot_id` of a list reading,
/// `run:<run>/frame:<frame>/<operation id>`, the frame the list's end check passed on; the form
/// of a mark's ([`resource_reading_snapshot_id`]), so every complete read is a new observation.
pub fn list_reading_snapshot_id(run: &str, frame: &str, operation_id: &str) -> String {
    resource_reading_snapshot_id(run, frame, operation_id)
}

/// Workflow #482 K1-L (`contracts/resource-readings.md`, "List readings", "How many were passed
/// over"): the `source_snapshot_id` of the count a list reading writes beside its list,
/// `run:<run>/frame:<frame>/<operation id>/passed_over`, the list's own frame. The count and the
/// list are two observations, as a mark's value and its capacity are
/// ([`resource_reading_capacity_snapshot_id`]), so each needs a snapshot id of its own.
pub fn list_reading_passed_over_snapshot_id(run: &str, frame: &str, operation_id: &str) -> String {
    format!(
        "{}/passed_over",
        list_reading_snapshot_id(run, frame, operation_id)
    )
}

/// Workflow #375 R5c: the `source_snapshot_id` of a resource reading taken on a run's terminal
/// frame, `run:<run>/frame:<frame>/<reading id>`, where `run` and `frame` are the identifiers'
/// canonical text. The frame retention view reads it back with
/// [`parse_resource_reading_snapshot_id`].
pub fn resource_reading_snapshot_id(run: &str, frame: &str, reading_id: &str) -> String {
    format!("run:{run}/frame:{frame}/{reading_id}")
}

/// Workflow #390 READ-1: the `source_snapshot_id` of a mark's capacity, the second reading of
/// its frame, `run:<run>/frame:<frame>/<reading id>/capacity`. Like two marks read on one
/// frame (Workflow #384 D2-S2), the value and the capacity are two observations, so each is
/// refreshed, adjusted and invalidated on its own; the fact store refuses a second observation
/// under a snapshot id that already names an active record (`fact_observation_version_conflict`).
/// [`parse_resource_reading_snapshot_id`] reads the run and the frame back.
pub fn resource_reading_capacity_snapshot_id(run: &str, frame: &str, reading_id: &str) -> String {
    format!(
        "{}/capacity",
        resource_reading_snapshot_id(run, frame, reading_id)
    )
}

/// The run and the frame that a resource reading's `source_snapshot_id` names; `None` for any
/// text that [`resource_reading_snapshot_id`] does not write.
pub fn parse_resource_reading_snapshot_id(value: &str) -> Option<(crate::RunId, crate::FrameId)> {
    let (run, rest) = value.strip_prefix("run:")?.split_once("/frame:")?;
    let (frame, reading_id) = rest.split_once('/')?;
    if reading_id.is_empty() {
        return None;
    }
    let run = serde_json::from_value(serde_json::Value::String(run.to_owned())).ok()?;
    let frame = serde_json::from_value(serde_json::Value::String(frame.to_owned())).ok()?;
    Some((run, frame))
}

/// Workflow #384 D2-S3: the `source_detector` prefix of a resource adjustment the Runtime wrote,
/// `resource_adjustment:<entry task id>/<adjustment id>`.
pub const RESOURCE_ADJUSTMENT_DETECTOR_PREFIX: &str = "resource_adjustment:";

/// Workflow #384 D2-S3 (D2 model §3.6): the `source_snapshot_id` of a resource adjustment,
/// `run:<run>/frame:<frame>/<adjustment id>/base:<event>`: the run, the frame its operation was
/// confirmed on and the `fact.published` event of the record it adjusted, each as its
/// identifier's canonical text. [`parse_resource_reading_snapshot_id`] reads the run and the
/// frame back.
pub fn resource_adjustment_snapshot_id(
    run: &str,
    frame: &str,
    adjustment_id: &str,
    base_event: &str,
) -> String {
    format!("run:{run}/frame:{frame}/{adjustment_id}/base:{base_event}")
}

/// Workflow #384 D2-S3 (D2 model §3.6): whether `data` drops a realistic instance fact
/// (`resource.*`, `inventory.*`) because an operation that declares an adjustment of it was
/// confirmed and no reading of the key followed. Its trigger is that step's `task.step_finished`;
/// the record need not list the trigger's type in `invalidate_on`.
pub fn is_adjustment_invalidation(data: &FactInvalidationEventData) -> bool {
    data.invalidated_by_event_type == EventType::TaskStepFinished
        && matches!(data.scope, FactScope::Instance { .. })
        && (data.key.starts_with("resource.") || data.key.starts_with("inventory."))
}

// Interface anchor `ledger` revision 11 (contracts/component-interfaces.md): the expiry
// reclamation's form and margin; a change of either moves the revision.
/// Workflow #503 FACT-R (`contracts/instance-fact-store.md`, "Expiry reclamations"): how long a
/// record must have been expired before a publication that needs its room may reclaim it, seven
/// days. It is the format's, not a configuration key, as [`MAX_FACT_RECORD_LIST_ROWS`] is: the
/// State projection checks every reclamation against it, so a configured value would let one build
/// write a reclamation that another refuses.
pub const FACT_RECLAIM_AFTER_EXPIRY_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

/// Workflow #503 FACT-R (`contracts/instance-fact-store.md`, "Expiry reclamations"): whether `data`
/// drops `record` because the record expired long ago and a publication needed its room. Its
/// trigger is the reclamation's Warning `runtime.failed`, which the record does not list in
/// `invalidate_on`; the record has an expiry, and the invalidation's time is that expiry, so the
/// key's "not newer" floor is computed from the record alone. That the expiry lay more than
/// [`FACT_RECLAIM_AFTER_EXPIRY_MS`] before the trigger is checked where the trigger is at hand.
pub fn is_expiry_reclamation(data: &FactInvalidationEventData, record: &FactRecord) -> bool {
    data.invalidated_by_event_type == EventType::RuntimeFailed
        && record.scope == data.scope
        && record.key == data.key
        && record.source_snapshot_id == data.source_snapshot_id
        && !record.invalidate_on.contains(&EventType::RuntimeFailed)
        && record.expires_at_unix_ms == Some(data.invalidated_at_unix_ms)
}

impl FactRecord {
    /// A manually set priority offset without expiry: the inline integer `offset_milli` under
    /// `session.task.<task_id>.priority_offset`, full confidence, no invalidating events. The
    /// snapshot identity is the SHA-256 of (scope, key, offset, observation time, detector),
    /// so an identical retry is idempotent and any change is a new observation.
    pub fn priority_offset(
        scope: FactScope,
        task_id: &str,
        offset_milli: i64,
        observed_at_unix_ms: u64,
        source_detector: &str,
    ) -> Result<Self, SanitizationError> {
        use sha2::{Digest, Sha256};
        let key = priority_offset_fact_key(task_id);
        let identity = serde_json::to_vec(&(
            &scope,
            &key,
            offset_milli,
            observed_at_unix_ms,
            source_detector,
        ))
        .map_err(|_| {
            SanitizationError::new(SanitizationCode::InvalidFactRecord, "priority_offset")
        })?;
        let digest = format!("{:x}", Sha256::digest(identity));
        let record = Self {
            scope,
            key,
            content: FactContent::Inline {
                value: FactValue::Integer(offset_milli),
            },
            observed_at_unix_ms,
            expires_at_unix_ms: None,
            ttl_policy: None,
            confidence_milli: 1_000,
            source_detector: source_detector.to_owned(),
            source_snapshot_id: format!("snapshot:priority-offset:{digest}"),
            schema_version: "fact.v1".to_owned(),
            resource_bundle_hash: digest,
            invalidate_on: Vec::new(),
        };
        record.validate()?;
        Ok(record)
    }

    /// Workflow #411 B15 R6 (model-b15 §5.1): one scope's remedy choices without expiry, the
    /// inline record list `rows` under `session.remedy.choices`, full confidence, no
    /// invalidating events, its snapshot identity [`remedy_choices_snapshot_id`]. Whether the
    /// rows follow the write rule is the Runtime's check; this only builds the record.
    pub fn remedy_choices(
        scope: FactScope,
        rows: Vec<BTreeMap<String, FactScalar>>,
        observed_at_unix_ms: u64,
        source_detector: &str,
    ) -> Result<Self, SanitizationError> {
        let digest = remedy_choices_digest(&scope, &rows, observed_at_unix_ms)?;
        let record = Self {
            scope,
            key: REMEDY_CHOICES_FACT_KEY.to_owned(),
            content: FactContent::Inline {
                value: FactValue::RecordList(rows),
            },
            observed_at_unix_ms,
            expires_at_unix_ms: None,
            ttl_policy: None,
            confidence_milli: 1_000,
            source_detector: source_detector.to_owned(),
            source_snapshot_id: format!("{REMEDY_CHOICES_SNAPSHOT_PREFIX}{digest}"),
            schema_version: "fact.v1".to_owned(),
            resource_bundle_hash: digest,
            invalidate_on: Vec::new(),
        };
        record.validate()?;
        Ok(record)
    }
}

/// One adapter observation, committed as one durable fact event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactObservation {
    pub records: Vec<FactRecord>,
}

impl FactObservation {
    /// Measures the current encoding: write side only (publish requests, drafts,
    /// `EventPayload::validate_write_bounds`); a decoded `fact.published` is checked with the
    /// structural `validate_fact_observation` (Workflow #191 B1-S1).
    pub fn validate(&self) -> Result<(), SanitizationError> {
        validate_fact_observation(self.records.iter())?;
        if serde_json::to_vec(self)
            .map_err(|_| {
                SanitizationError::new(SanitizationCode::InvalidFactObservation, "records")
            })?
            .len()
            > MAX_FACT_OBSERVATION_BYTES
        {
            return Err(SanitizationError::new(
                SanitizationCode::FactObservationTooLarge,
                "records",
            ));
        }
        Ok(())
    }
}

pub(crate) fn validate_fact_observation<'a>(
    records: impl Iterator<Item = &'a FactRecord>,
) -> Result<(), SanitizationError> {
    let mut records = records.peekable();
    let first = records
        .peek()
        .copied()
        .ok_or_else(|| SanitizationError::new(SanitizationCode::EmptyFactObservation, "records"))?;
    let mut keys = BTreeSet::new();
    for record in records {
        record.validate()?;
        if !keys.insert(&record.key)
            || keys.len() > MAX_FACT_RECORDS
            || record.scope != first.scope
            || record.source_snapshot_id != first.source_snapshot_id
            || record.observed_at_unix_ms != first.observed_at_unix_ms
            || record.expires_at_unix_ms != first.expires_at_unix_ms
            || record.ttl_policy != first.ttl_policy
            || record.source_detector != first.source_detector
            || record.resource_bundle_hash != first.resource_bundle_hash
            || record.schema_version != first.schema_version
            || record.invalidate_on != first.invalidate_on
        {
            return Err(SanitizationError::new(
                SanitizationCode::InconsistentFactObservation,
                "records",
            ));
        }
    }
    Ok(())
}

/// Selects the ownership and sharing boundary for a fact.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FactScope {
    Instance { instance_id: String },
    Server { server_id: String },
    Game { game_id: String },
}

/// Scalar field value used inside a bounded record-list fact.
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

/// Closed value model accepted by scheduling predicates.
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

/// Keeps small values inline while large evidence remains artifact-backed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FactContent {
    Inline {
        value: FactValue,
    },
    Artifact {
        artifact: ProjectedArtifactReference,
    },
}

/// Identifies the reviewed authority that selected a fact family's TTL bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactTtlSource {
    DetectorContract,
    CatalogPolicy,
    RuntimeDefault,
}

/// Pins the legal freshness interval for one published fact family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactTtlPolicy {
    pub minimum_ms: u64,
    pub maximum_ms: u64,
    pub source: FactTtlSource,
}

/// Durable fact publication record owned and validated by Runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactRecord {
    pub scope: FactScope,
    pub key: String,
    pub content: FactContent,
    pub observed_at_unix_ms: u64,
    pub expires_at_unix_ms: Option<u64>,
    #[serde(default)]
    pub ttl_policy: Option<FactTtlPolicy>,
    pub confidence_milli: u16,
    pub source_detector: String,
    pub source_snapshot_id: String,
    pub schema_version: String,
    pub resource_bundle_hash: String,
    pub invalidate_on: Vec<EventType>,
}

/// Auditable reason and trigger for invalidating one published fact snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactInvalidationEventData {
    pub scope: FactScope,
    pub key: String,
    pub source_snapshot_id: String,
    pub invalidated_at_unix_ms: u64,
    pub invalidated_by_event_id: EventId,
    pub invalidated_by_event_type: EventType,
}

/// Instance identity plus its server and game sharing scopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceFactContext {
    pub instance_id: String,
    pub server_id: String,
    pub game_id: String,
}

/// Immutable fact projection pinned to one GlobalLedger position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceFactSnapshot {
    pub snapshot_id: String,
    pub ledger_position: u64,
    pub context: InstanceFactContext,
    pub records: Vec<FactRecord>,
}

/// Explicit reasons why a fact cannot be consumed as known input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactUnknownReason {
    Missing,
    Expired,
    LowConfidence,
    NonInline,
    TypeMismatch,
}

/// Resolution result that preserves unknown instead of coercing it to false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactResolution<'a> {
    Known(&'a FactRecord),
    Unknown {
        reason: FactUnknownReason,
        detection_key: String,
    },
}

impl FactRecord {
    /// Validates the bounded storage, freshness, provenance, and invalidation contract.
    pub fn validate(&self) -> Result<(), SanitizationError> {
        self.scope.validate()?;
        validate_fact_key(&self.key)?;
        validate_token(&self.source_detector, "source_detector")?;
        validate_token(&self.source_snapshot_id, "source_snapshot_id")?;
        validate_token(&self.schema_version, "schema_version")?;
        validate_sha256(&self.resource_bundle_hash, "resource_bundle_hash")?;
        if self.observed_at_unix_ms == 0
            || self.confidence_milli > 1_000
            || self.invalidate_on.len() > MAX_INVALIDATION_EVENTS
            || self
                .invalidate_on
                .iter()
                .enumerate()
                .any(|(index, event_type)| self.invalidate_on[..index].contains(event_type))
            || self.invalidate_on.iter().any(|event_type| {
                matches!(
                    event_type,
                    EventType::FactPublished | EventType::FactInvalidated
                )
            })
        {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidFactRecord,
                "fact",
            ));
        }
        match (&self.expires_at_unix_ms, &self.ttl_policy) {
            (None, None) => {}
            (Some(expires), Some(policy)) => {
                policy.validate()?;
                let ttl_ms = expires
                    .checked_sub(self.observed_at_unix_ms)
                    .ok_or_else(|| {
                        SanitizationError::new(
                            SanitizationCode::FactTtlExpiryInvalid,
                            "expires_at_unix_ms",
                        )
                    })?;
                if !(policy.minimum_ms..=policy.maximum_ms).contains(&ttl_ms) {
                    return Err(SanitizationError::new(
                        SanitizationCode::FactTtlOutOfBounds,
                        "expires_at_unix_ms",
                    ));
                }
            }
            _ => {
                return Err(SanitizationError::new(
                    SanitizationCode::FactTtlPolicyMissing,
                    "ttl_policy",
                ));
            }
        }
        self.content.validate()
    }

    /// Reports expiry without mutating or deleting the durable fact.
    pub fn is_expired(&self, now_unix_ms: u64) -> bool {
        self.expires_at_unix_ms
            .is_some_and(|expires| now_unix_ms > expires)
    }
}

impl FactTtlPolicy {
    pub fn validate(&self) -> Result<(), SanitizationError> {
        if self.minimum_ms < MIN_FACT_TTL_MS
            || self.maximum_ms > MAX_FACT_TTL_MS
            || self.minimum_ms > self.maximum_ms
        {
            return Err(SanitizationError::new(
                SanitizationCode::FactTtlPolicyInvalid,
                "ttl_policy",
            ));
        }
        Ok(())
    }
}

impl FactScope {
    /// Validates the selected scope identifier.
    pub fn validate(&self) -> Result<(), SanitizationError> {
        let (value, field) = match self {
            Self::Instance { instance_id } => {
                return crate::validate_instance_alias(instance_id).map_err(|_| {
                    SanitizationError::new(SanitizationCode::InvalidFactToken, "instance_id")
                });
            }
            Self::Server { server_id } => (server_id, "server_id"),
            Self::Game { game_id } => (game_id, "game_id"),
        };
        validate_token(value, field)
    }

    /// Returns whether this scope contributes to an instance projection.
    pub fn matches(&self, context: &InstanceFactContext) -> bool {
        match self {
            Self::Instance { instance_id } => instance_id == &context.instance_id,
            Self::Server { server_id } => server_id == &context.server_id,
            Self::Game { game_id } => game_id == &context.game_id,
        }
    }

    fn specificity(&self) -> u8 {
        match self {
            Self::Instance { .. } => 3,
            Self::Server { .. } => 2,
            Self::Game { .. } => 1,
        }
    }
}

impl FactContent {
    fn validate(&self) -> Result<(), SanitizationError> {
        match self {
            Self::Inline { value } => value.validate(),
            Self::Artifact { artifact } => artifact.validate(),
        }
    }
}

impl FactValue {
    fn validate(&self) -> Result<(), SanitizationError> {
        match self {
            Self::String(value) => validate_text(value, "fact_value"),
            Self::RecordList(records) => {
                if records.len() > MAX_FACT_RECORD_LIST_ROWS {
                    return Err(SanitizationError::new(
                        SanitizationCode::FactRecordLimitExceeded,
                        "fact_value",
                    ));
                }
                for record in records {
                    if record.len() > MAX_FACT_RECORD_FIELDS {
                        return Err(SanitizationError::new(
                            SanitizationCode::FactFieldLimitExceeded,
                            "fact_value",
                        ));
                    }
                    for (key, value) in record {
                        validate_token(key, "fact_field")?;
                        if let FactScalar::String(value) = value {
                            validate_text(value, "fact_field_value")?;
                        }
                    }
                }
                Ok(())
            }
            Self::Boolean(_) | Self::Integer(_) | Self::TimestampMs(_) | Self::DurationMs(_) => {
                Ok(())
            }
        }
    }
}

impl InstanceFactContext {
    /// Validates all three identifiers used to build a scoped projection.
    pub fn validate(&self) -> Result<(), SanitizationError> {
        crate::validate_instance_alias(&self.instance_id).map_err(|_| {
            SanitizationError::new(SanitizationCode::InvalidFactToken, "instance_id")
        })?;
        validate_token(&self.server_id, "server_id")?;
        validate_token(&self.game_id, "game_id")
    }
}

impl InstanceFactSnapshot {
    /// Validates the pinned projection and rejects duplicate or out-of-scope records.
    pub fn validate(&self) -> Result<(), SanitizationError> {
        validate_token(&self.snapshot_id, "fact_snapshot_id")?;
        self.context.validate()?;
        if self.ledger_position == 0 || self.records.len() > MAX_FACT_RECORDS {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidFactSnapshot,
                "fact_snapshot",
            ));
        }
        let mut identities = BTreeSet::new();
        for record in &self.records {
            record.validate()?;
            if !record.scope.matches(&self.context)
                || !identities.insert((record.scope.clone(), record.key.clone()))
            {
                return Err(SanitizationError::new(
                    SanitizationCode::InvalidFactSnapshotRecord,
                    "fact_snapshot",
                ));
            }
        }
        Ok(())
    }

    /// Resolves the most specific fact while preserving missing and stale states as unknown.
    pub fn resolve(&self, key: &str, now_unix_ms: u64) -> FactResolution<'_> {
        let candidate = self
            .records
            .iter()
            .filter(|record| record.key == key && record.scope.matches(&self.context))
            .max_by_key(|record| record.scope.specificity());
        let Some(record) = candidate else {
            return FactResolution::Unknown {
                reason: FactUnknownReason::Missing,
                detection_key: key.to_owned(),
            };
        };
        if record.is_expired(now_unix_ms) {
            return FactResolution::Unknown {
                reason: FactUnknownReason::Expired,
                detection_key: key.to_owned(),
            };
        }
        if record.confidence_milli == 0 {
            return FactResolution::Unknown {
                reason: FactUnknownReason::LowConfidence,
                detection_key: key.to_owned(),
            };
        }
        FactResolution::Known(record)
    }

    /// Resolves only path-safe inline strings from the `env.` fact family.
    pub fn resolve_environment_string(
        &self,
        key: &str,
        now_unix_ms: u64,
    ) -> Result<&str, FactUnknownReason> {
        let fact_key = format!("env.{key}");
        let record = match self.resolve(&fact_key, now_unix_ms) {
            FactResolution::Known(record) => record,
            FactResolution::Unknown { reason, .. } => return Err(reason),
        };
        let FactContent::Inline {
            value: FactValue::String(value),
        } = &record.content
        else {
            return Err(match &record.content {
                FactContent::Artifact { .. } => FactUnknownReason::NonInline,
                FactContent::Inline { .. } => FactUnknownReason::TypeMismatch,
            });
        };
        if !path_safe_string(value) {
            return Err(FactUnknownReason::TypeMismatch);
        }
        Ok(value)
    }
}

/// One instance's facts as the general read `InstanceFactSnapshot` answers them (Workflow #389
/// MCP-4, register W2): every active record that applies to the instance, its own and those of
/// the server and the game the configuration binds it to, each with its observation and expiry
/// times. It carries no ledger position and no snapshot id (`contracts/ledger-observer.md` §13):
/// the read's `RuntimeStateSource` beside it says where the answer comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceFactView {
    /// The registered instance alias: the `instance_id` of the instance's own records.
    pub instance_alias: String,
    /// The server the configuration binds the instance to. It and `game_id` are both absent when
    /// the configuration binds none (a Runtime without a policy section); then only the
    /// instance's own records apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    /// The game the configuration binds the instance to, absent with `server_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    /// Ordered by key, then by scope (instance, server, game).
    pub records: Vec<FactRecord>,
}

impl InstanceFactView {
    /// Validates the read: the alias, the server and the game named together or not at all, at
    /// most 256 records, each valid, applying to the instance and named once by scope and key.
    pub fn validate(&self) -> Result<(), SanitizationError> {
        crate::validate_instance_alias(&self.instance_alias).map_err(|_| {
            SanitizationError::new(SanitizationCode::InvalidFactToken, "instance_alias")
        })?;
        match (&self.server_id, &self.game_id) {
            (Some(server_id), Some(game_id)) => {
                validate_token(server_id, "server_id")?;
                validate_token(game_id, "game_id")?;
            }
            (None, None) => {}
            _ => {
                return Err(SanitizationError::new(
                    SanitizationCode::InvalidFactSnapshot,
                    "fact_snapshot",
                ));
            }
        }
        if self.records.len() > MAX_FACT_RECORDS {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidFactSnapshot,
                "fact_snapshot",
            ));
        }
        let mut identities = BTreeSet::new();
        for record in &self.records {
            record.validate()?;
            let applies = match &record.scope {
                FactScope::Instance { instance_id } => *instance_id == self.instance_alias,
                FactScope::Server { server_id } => self.server_id.as_ref() == Some(server_id),
                FactScope::Game { game_id } => self.game_id.as_ref() == Some(game_id),
            };
            if !applies || !identities.insert((&record.scope, record.key.as_str())) {
                return Err(SanitizationError::new(
                    SanitizationCode::InvalidFactSnapshotRecord,
                    "fact_snapshot",
                ));
            }
        }
        Ok(())
    }
}

/// Workflow #503 FACT-P (since 0.12.105, `runtime-client` 16; `contracts/instance-fact-store.md`,
/// "The frame bound with long lists"): the serialized bytes of the records one page of the instance
/// fact read holds at most, the bound of an event page; a page holds at least one record however
/// large (a record is at most an observation's 512 KiB). The host takes three quarters of its frame
/// when that is less (never on a frame of 1 MiB).
pub const MAX_INSTANCE_FACT_PAGE_BYTES: usize = 768 * 1024;

/// Workflow #503 FACT-P fix round 1 (ruling 2): the order of the instance fact store's views, a
/// record's `(key, scope)` against another's: by key, then by scope (instance, server, game). The
/// one comparison the store sorts an [`InstanceFactView`] and an instance's snapshot by, and
/// [`InstanceFactCursor::precedes`] cuts and checks a page by.
pub fn fact_view_order(left: (&str, &FactScope), right: (&str, &FactScope)) -> std::cmp::Ordering {
    left.0.cmp(right.0).then_with(|| left.1.cmp(right.1))
}

/// Workflow #503 FACT-P: a record's place in the order of an [`InstanceFactView`], by key, then by
/// scope (instance, server, game): the cursor of the instance fact read in pages. A page answers
/// the records after it; the next page's cursor is the page's last record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceFactCursor {
    pub key: String,
    pub scope: FactScope,
}

impl InstanceFactCursor {
    /// The place of `record`.
    pub fn of(record: &FactRecord) -> Self {
        Self {
            key: record.key.clone(),
            scope: record.scope.clone(),
        }
    }

    /// Whether `record` comes after this place in a view's order ([`fact_view_order`]): its key,
    /// or at the same key its scope, is greater. Every page is cut and checked by it.
    pub fn precedes(&self, record: &FactRecord) -> bool {
        fact_view_order(
            (self.key.as_str(), &self.scope),
            (record.key.as_str(), &record.scope),
        )
        .is_lt()
    }

    /// Validates the place: an instance fact key and a scope.
    pub fn validate(&self) -> Result<(), SanitizationError> {
        self.scope.validate()?;
        validate_fact_key(&self.key)
    }
}

/// Workflow #503 FACT-P: the request member of `InstanceFactSnapshot` that asks for one page: the
/// records after `after` (absent: from the first record).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceFactPage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<InstanceFactCursor>,
}

/// Workflow #503 FACT-P: what one page answers beside its records, only to a request that asked for
/// a page: how many records the view held when the page was read (after the key prefix, before
/// the page), and where the next page starts, absent on the last page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceFactPageAnswer {
    pub view_records: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<InstanceFactCursor>,
}

pub(crate) fn validate_fact_invalidation(
    data: &FactInvalidationEventData,
) -> Result<(), SanitizationError> {
    data.scope.validate()?;
    validate_fact_key(&data.key)?;
    validate_token(&data.source_snapshot_id, "source_snapshot_id")?;
    if data.invalidated_at_unix_ms == 0
        || matches!(
            data.invalidated_by_event_type,
            EventType::FactPublished | EventType::FactInvalidated
        )
    {
        return Err(SanitizationError::new(
            SanitizationCode::InvalidFactInvalidation,
            "fact_invalidation",
        ));
    }
    Ok(())
}

pub(crate) fn validate_fact_key(value: &str) -> Result<(), SanitizationError> {
    const FAMILIES: [&str; 8] = [
        "identity.",
        "display.",
        "session.",
        "resource.",
        "inventory.",
        "timeline.",
        "health.",
        "env.",
    ];
    if value.len() > MAX_FACT_KEY_BYTES || !FAMILIES.iter().any(|prefix| value.starts_with(prefix))
    {
        return Err(SanitizationError::new(
            SanitizationCode::InvalidFactKey,
            "fact_key",
        ));
    }
    validate_token(value, "fact_key")
}

/// Workflow #428 S168-LB1a: the `key_prefix` of an `InstanceFactSnapshot` request, the start of an
/// instance fact key: not empty, at most a key's 192 bytes, no control character.
pub(crate) fn validate_fact_key_prefix(value: &str) -> Result<(), SanitizationError> {
    if value.is_empty() || value.len() > MAX_FACT_KEY_BYTES || value.chars().any(char::is_control) {
        return Err(SanitizationError::new(
            SanitizationCode::InvalidFactKey,
            "key_prefix",
        ));
    }
    Ok(())
}

fn validate_token(value: &str, field: &'static str) -> Result<(), SanitizationError> {
    if value.is_empty() || value.len() > MAX_FACT_TEXT_BYTES || value.chars().any(char::is_control)
    {
        return Err(SanitizationError::new(
            SanitizationCode::InvalidFactToken,
            field,
        ));
    }
    Ok(())
}

fn validate_text(value: &str, field: &'static str) -> Result<(), SanitizationError> {
    if value.len() > MAX_FACT_TEXT_BYTES || value.chars().any(char::is_control) {
        return Err(SanitizationError::new(
            SanitizationCode::InvalidFactText,
            field,
        ));
    }
    Ok(())
}

fn validate_sha256(value: &str, field: &'static str) -> Result<(), SanitizationError> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(SanitizationError::new(
            SanitizationCode::InvalidFactHash,
            field,
        ))
    }
}

fn path_safe_string(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && !value.contains('/')
        && !value.contains('\\')
        && !value.contains(':')
        && !value.contains("..")
        && !Path::new(value).is_absolute()
}

// Workflow #522 BOOK-B1: the version 1 format of an instance's resource book `session.book`.
mod resource_book;
pub use resource_book::*;

// Workflow #428 S168-LB1a: the row bound of a record list, the records' bound and the instance fact
// read's new members.
#[cfg(test)]
#[path = "fact/gate_428_s168_lb1a.rs"]
mod gate_428_s168_lb1a;

// Workflow #522 BOOK-B1: the resource book's format, read and written whole.
#[cfg(test)]
#[path = "fact/gate_522_book_b1.rs"]
mod gate_522_book_b1;

// Workflow #522 BOOK-B4b-1: version 2 of the resource book's format, and version 1 still read.
#[cfg(test)]
#[path = "fact/gate_522_book_b4b1.rs"]
mod gate_522_book_b4b1;

// Workflow #503 FACT-P (register §1.563): the instance fact read in pages, its members' shapes.
#[cfg(test)]
#[path = "fact/gate_503_factp.rs"]
mod gate_503_factp;

#[cfg(test)]
mod tests {
    use super::*;

    fn record(scope: FactScope, value: &str, expires: Option<u64>) -> FactRecord {
        FactRecord {
            scope,
            key: "env.theme".to_owned(),
            content: FactContent::Inline {
                value: FactValue::String(value.to_owned()),
            },
            observed_at_unix_ms: 1_000,
            expires_at_unix_ms: expires,
            ttl_policy: expires.map(|_| FactTtlPolicy {
                minimum_ms: 1,
                maximum_ms: 10_000,
                source: FactTtlSource::DetectorContract,
            }),
            confidence_milli: 900,
            source_detector: "detector.theme".to_owned(),
            source_snapshot_id: "snapshot:source".to_owned(),
            schema_version: "fact.v1".to_owned(),
            resource_bundle_hash: "a".repeat(64),
            invalidate_on: vec![EventType::RuntimeTakeover],
        }
    }

    #[test]
    fn scope_specificity_and_expiry_are_explicit() {
        let snapshot = InstanceFactSnapshot {
            snapshot_id: "snapshot:fact".to_owned(),
            ledger_position: 1,
            context: InstanceFactContext {
                instance_id: "instance-a".to_owned(),
                server_id: "server-a".to_owned(),
                game_id: "game-a".to_owned(),
            },
            records: vec![
                record(
                    FactScope::Server {
                        server_id: "server-a".to_owned(),
                    },
                    "Shared",
                    None,
                ),
                record(
                    FactScope::Instance {
                        instance_id: "instance-a".to_owned(),
                    },
                    "Specific",
                    Some(2_000),
                ),
            ],
        };
        snapshot.validate().expect("snapshot");
        assert_eq!(
            snapshot.resolve_environment_string("theme", 1_500),
            Ok("Specific")
        );
        assert_eq!(
            snapshot.resolve_environment_string("theme", 3_000),
            Err(FactUnknownReason::Expired)
        );
    }

    #[test]
    fn environment_strings_have_a_separate_path_safety_gate() {
        let snapshot = InstanceFactSnapshot {
            snapshot_id: "snapshot:fact".to_owned(),
            ledger_position: 1,
            context: InstanceFactContext {
                instance_id: "instance-a".to_owned(),
                server_id: "server-a".to_owned(),
                game_id: "game-a".to_owned(),
            },
            records: vec![record(
                FactScope::Instance {
                    instance_id: "instance-a".to_owned(),
                },
                "../unsafe",
                None,
            )],
        };
        assert_eq!(
            snapshot.resolve_environment_string("theme", 1_500),
            Err(FactUnknownReason::TypeMismatch)
        );
    }

    #[test]
    fn expiring_facts_require_a_bounded_ttl_policy() {
        let valid = record(
            FactScope::Instance {
                instance_id: "instance-a".to_owned(),
            },
            "Neutral",
            Some(2_000),
        );
        valid.validate().expect("bounded fact TTL");

        let mut missing = valid.clone();
        missing.ttl_policy = None;
        assert_eq!(
            missing
                .validate()
                .expect_err("missing TTL policy must be rejected")
                .code()
                .as_str(),
            "fact_ttl_policy_missing"
        );

        let mut legacy_shape = serde_json::to_value(&valid).expect("fact JSON");
        legacy_shape
            .as_object_mut()
            .expect("fact object")
            .remove("ttl_policy");
        let decoded: FactRecord = serde_json::from_value(legacy_shape).expect("legacy fact shape");
        assert_eq!(
            decoded
                .validate()
                .expect_err("legacy expiring fact must be rejected explicitly")
                .code()
                .as_str(),
            "fact_ttl_policy_missing"
        );

        let mut below_family_minimum = valid.clone();
        below_family_minimum.ttl_policy = Some(FactTtlPolicy {
            minimum_ms: 2_000,
            maximum_ms: 3_000,
            source: FactTtlSource::CatalogPolicy,
        });
        assert_eq!(
            below_family_minimum
                .validate()
                .expect_err("out-of-family TTL must be rejected")
                .code()
                .as_str(),
            "fact_ttl_out_of_bounds"
        );

        let mut invalid_family = valid;
        invalid_family.ttl_policy = Some(FactTtlPolicy {
            minimum_ms: MAX_FACT_TTL_MS,
            maximum_ms: MIN_FACT_TTL_MS,
            source: FactTtlSource::RuntimeDefault,
        });
        assert_eq!(
            invalid_family
                .validate()
                .expect_err("invalid TTL policy must be rejected")
                .code()
                .as_str(),
            "fact_ttl_policy_invalid"
        );

        let mut oversized_family = record(
            FactScope::Instance {
                instance_id: "instance-a".to_owned(),
            },
            "Neutral",
            Some(2_000),
        );
        oversized_family.ttl_policy = Some(FactTtlPolicy {
            minimum_ms: MIN_FACT_TTL_MS,
            maximum_ms: MAX_FACT_TTL_MS + 1,
            source: FactTtlSource::DetectorContract,
        });
        assert_eq!(
            oversized_family
                .validate()
                .expect_err("oversized TTL family must be rejected")
                .code()
                .as_str(),
            "fact_ttl_policy_invalid"
        );
    }
}
