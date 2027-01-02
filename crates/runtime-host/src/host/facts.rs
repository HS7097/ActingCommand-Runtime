// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{FactCapacityCode, HostCode, HostLocation};
use crate::fact_store::{MAX_INSTANCE_FACTS, priority_offset_milli, valid_priority_offset_task_id};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::{
    CaptureExtent, CaptureGeometryObservation, CaptureRotation, CaptureRotationObservation,
    DISPLAY_FRAME_EXTENT_FACT_KEY, GOAL_RECORDS_FACT_KEY, RESOURCE_TARGETS_FACT_KEY,
    priority_offset_task_id,
};

/// `source_detector` of the three configuration-seeded policy instance facts.
const POLICY_INSTANCE_SEED_DETECTOR: &str = "runtime.policy-configuration";
const POLICY_INSTANCE_SEED_SCHEMA: &str = "fact.v1";
/// `source_detector` and `source_snapshot_id` prefix of the `session.instance.available = false`
/// records a failed backend self-check publishes (Workflow #317 sc2).
const BACKEND_SELFCHECK_AVAILABILITY_DETECTOR: &str = "runtime.backend-selfcheck";
pub(super) const BACKEND_SELFCHECK_AVAILABILITY_SNAPSHOT_PREFIX: &str = "backend_selfcheck:";
/// Workflow #398 RD-1b (model-398 v1.1 §3.6, §4.2): `source_detector` and `source_snapshot_id`
/// prefix of the `session.instance.available = false` records a handset's device link
/// publishes, `device_link:<state>`, beside `backend_selfcheck:`.
const DEVICE_LINK_AVAILABILITY_DETECTOR: &str = "runtime.device-link";
const DEVICE_LINK_AVAILABILITY_SNAPSHOT_PREFIX: &str = "device_link:";
/// The device-link state of a handset the private binding file binds no device to.
pub(super) const DEVICE_LINK_UNBOUND: &str = "unbound";
/// Workflow #398 RD-5b (model-398 v1.1 §7.6): `source_detector` and `source_snapshot_id` prefix
/// of the `session.instance.available = false` records a handset's device-state hold publishes,
/// `device_state:<hold>`, beside `backend_selfcheck:` and `device_link:`.
const DEVICE_STATE_AVAILABILITY_DETECTOR: &str = "runtime.device-state";
const DEVICE_STATE_AVAILABILITY_SNAPSHOT_PREFIX: &str = "device_state:";
/// Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): `source_detector` and
/// `source_snapshot_id` prefix of the `session.instance.available = false` record of a handset
/// whose device system this build has no backend for, `device_system:<system>` (an iOS handset:
/// `device_system:ios`), beside `device_link:` and `device_state:`.
const DEVICE_SYSTEM_AVAILABILITY_DETECTOR: &str = "runtime.device-system";
const DEVICE_SYSTEM_AVAILABILITY_SNAPSHOT_PREFIX: &str = "device_system:";
/// Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not resolve"):
/// `source_detector` and `source_snapshot_id` prefix of the `session.instance.available = false`
/// record of an instance whose emulator the start's discovery did not resolve,
/// `emulator_discovery:<the refusal's code>`, beside `device_system:`.
const EMULATOR_DISCOVERY_AVAILABILITY_DETECTOR: &str = "runtime.emulator-discovery";
const EMULATOR_DISCOVERY_AVAILABILITY_SNAPSHOT_PREFIX: &str = "emulator_discovery:";
/// Workflow #285 R5: every `source_detector` above, the sources the Runtime names itself as in the
/// three policy instance facts, which `reclaim-undo` tells its own ones by. One more of them belongs here.
pub(crate) const POLICY_INSTANCE_FACT_DETECTORS: [&str; 6] = [
    POLICY_INSTANCE_SEED_DETECTOR,
    BACKEND_SELFCHECK_AVAILABILITY_DETECTOR,
    DEVICE_LINK_AVAILABILITY_DETECTOR,
    DEVICE_STATE_AVAILABILITY_DETECTOR,
    DEVICE_SYSTEM_AVAILABILITY_DETECTOR,
    EMULATOR_DISCOVERY_AVAILABILITY_DETECTOR,
];

// Workflow #392 DA-A (model 392 v1.1, section 8.1): the instance's display, recorded and never
// checked. `display.aspect` has no reader in the Runtime (architecture guard DA-A-T3).
/// `source_detector` of the instance display facts.
const DISPLAY_FACT_DETECTOR: &str = "runtime.display-adapter";
const DISPLAY_FACT_SCHEMA: &str = "fact.v1";
// The device frame, one `record_list` row `{width, height}`, is the contract crate's
// `DISPLAY_FRAME_EXTENT_FACT_KEY` (Workflow #392 DA-5cd fix round 1: one home for the key, which
// the Lab's `record start` reads).
/// The display rotation: `r0`, `r90`, `r180`, `r270` or `unknown`.
const DISPLAY_ROTATION_FACT_KEY: &str = "display.rotation";
/// The frame's orientation: `landscape`, `portrait` or `square`.
const DISPLAY_ORIENTATION_FACT_KEY: &str = "display.orientation";
/// The frame's aspect ratio: one `record_list` row `{width, height}` reduced by their greatest
/// common divisor.
const DISPLAY_ASPECT_FACT_KEY: &str = "display.aspect";

/// The display of one device frame (Workflow #392 DA-A, model 392 section 8.1).
struct DisplayFacts {
    width: u32,
    height: u32,
    rotation: &'static str,
    orientation: &'static str,
    aspect_width: u32,
    aspect_height: u32,
}

impl DisplayFacts {
    /// The frame's extent and its display's rotation (`None`: the source does not provide it).
    fn new(extent: CaptureExtent, rotation: Option<CaptureRotation>) -> Self {
        let (width, height) = (extent.width(), extent.height());
        let (mut divisor, mut remainder) = (width.max(height), width.min(height));
        while remainder != 0 {
            (divisor, remainder) = (remainder, divisor % remainder);
        }
        Self {
            width,
            height,
            rotation: match rotation {
                Some(CaptureRotation::R0) => "r0",
                Some(CaptureRotation::R90) => "r90",
                Some(CaptureRotation::R180) => "r180",
                Some(CaptureRotation::R270) => "r270",
                None => "unknown",
            },
            orientation: match width.cmp(&height) {
                std::cmp::Ordering::Greater => "landscape",
                std::cmp::Ordering::Less => "portrait",
                std::cmp::Ordering::Equal => "square",
            },
            aspect_width: width / divisor,
            aspect_height: height / divisor,
        }
    }

    /// One `record_list` row `{width, height}`.
    fn extent_value(width: u32, height: u32) -> ContractFactValue {
        ContractFactValue::RecordList(vec![BTreeMap::from([
            ("width".to_owned(), FactScalar::Integer(i64::from(width))),
            ("height".to_owned(), FactScalar::Integer(i64::from(height))),
        ])])
    }

    /// The four facts, in the key order of model 392 section 8.1.
    fn values(&self) -> [(&'static str, ContractFactValue); 4] {
        [
            (
                DISPLAY_FRAME_EXTENT_FACT_KEY,
                Self::extent_value(self.width, self.height),
            ),
            (
                DISPLAY_ROTATION_FACT_KEY,
                ContractFactValue::String(self.rotation.to_owned()),
            ),
            (
                DISPLAY_ORIENTATION_FACT_KEY,
                ContractFactValue::String(self.orientation.to_owned()),
            ),
            (
                DISPLAY_ASPECT_FACT_KEY,
                Self::extent_value(self.aspect_width, self.aspect_height),
            ),
        ]
    }

    /// Lowercase hex SHA-256 of the instance alias and the four values: the observation's
    /// `source_snapshot_id` (`display:<digest>`) and `resource_bundle_hash`.
    fn digest(&self, instance_alias: &str) -> String {
        format!(
            "{:x}",
            Sha256::digest(
                format!(
                    "{instance_alias}\n{}x{}\n{}\n{}\n{}x{}",
                    self.width,
                    self.height,
                    self.rotation,
                    self.orientation,
                    self.aspect_width,
                    self.aspect_height
                )
                .as_bytes()
            )
        )
    }
}

/// One `record_list` row per identifier, each holding the single string field `field`.
fn policy_instance_string_list_value(field: &str, identifiers: &[String]) -> ContractFactValue {
    ContractFactValue::RecordList(
        identifiers
            .iter()
            .map(|identifier| {
                BTreeMap::from([(field.to_owned(), FactScalar::String(identifier.clone()))])
            })
            .collect(),
    )
}

/// The stable hash a seed carries as `source_snapshot_id` and `resource_bundle_hash`: SHA-256
/// over the canonical JSON of (instance alias, key, configured value), as lowercase hex.
fn policy_instance_seed_digest(
    instance_id: &str,
    key: &str,
    value: &ContractFactValue,
) -> RuntimeHostResult<String> {
    let bytes = serde_json::to_vec(&(instance_id, key, value)).map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::PolicyInstanceSeedEncodeFailed,
            HostLocation::SeedPolicyInstanceFacts,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// The policy instance seeds of `instance` (Workflow #313 item 4), each key with its configured
/// value, in their order; Workflow #317 sc3: without `session.instance.available` for a device
/// self-checked instance (`self_checked`), whose preparation publishes it.
fn policy_instance_seeds(
    instance: &InstanceSnapshot,
    self_checked: bool,
) -> Vec<(&'static str, ContractFactValue)> {
    [
        (
            POLICY_INSTANCE_AVAILABLE_KEY,
            ContractFactValue::Boolean(instance.available),
        ),
        (
            POLICY_INSTANCE_CAPABILITIES_KEY,
            policy_instance_string_list_value(
                POLICY_INSTANCE_OPERATION_FIELD,
                &instance.capability_operation_ids,
            ),
        ),
        (
            POLICY_INSTANCE_PREFERRED_TASKS_KEY,
            policy_instance_string_list_value(
                POLICY_INSTANCE_TASK_FIELD,
                &instance.preferred_task_ids,
            ),
        ),
    ]
    .into_iter()
    .filter(|(key, _)| !self_checked || *key != POLICY_INSTANCE_AVAILABLE_KEY)
    .collect()
}

/// One seed record of the policy instance of `scope`: its `key` holding `content`, from
/// `source_snapshot_id` with the seed's `digest`, observed at `observed_at_unix_ms`.
fn policy_instance_seed_record(
    scope: &FactScope,
    key: &str,
    content: FactContent,
    source_snapshot_id: String,
    digest: String,
    observed_at_unix_ms: u64,
) -> FactRecord {
    FactRecord {
        scope: scope.clone(),
        key: key.to_owned(),
        content,
        observed_at_unix_ms,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: POLICY_INSTANCE_SEED_DETECTOR.to_owned(),
        source_snapshot_id,
        schema_version: POLICY_INSTANCE_SEED_SCHEMA.to_owned(),
        resource_bundle_hash: digest,
        invalidate_on: Vec::new(),
    }
}

/// Workflow #455 G-R2a (the coordinator's ruling of 11-14 on #1702): whether `ResourceTargetView`
/// answers no `active` for a stored `session.resource_targets` record (no policy: a withdrawal, a
/// v3 record of entries alone), judged by the read's own reading
/// (`actingcommand_policy::resource_targets_without_active`); its version is then `0`.
fn resource_targets_without_active(record: &FactRecord, now_unix_ms: u64) -> bool {
    match (&record.scope, &record.content) {
        (
            FactScope::Instance { instance_id },
            FactContent::Inline {
                value: ContractFactValue::RecordList(rows),
            },
        ) => actingcommand_policy::resource_targets_without_active(
            rows,
            record.observed_at_unix_ms,
            record.expires_at_unix_ms,
            instance_id,
            now_unix_ms,
        ),
        _ => false,
    }
}

/// Which entry publishes an observation (Workflow #308 RT-S1a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FactPublicationPurpose {
    /// `PublishFact` / `PublishFacts` and the Runtime's own publications; never the resource
    /// target policy key.
    Ordinary,
    /// `ApplyResourceTargets`: exactly one instance-scoped `session.resource_targets` record.
    /// Workflow #455 T1-R: with `expected_version`, under `fact_write_gate` the record is
    /// refused when the key's active record is of another version (its `fact.published`
    /// sequence, `0` without one; Workflow #455 G-R2a: `0` whenever the view answers no `active`,
    /// as it answers it); without it nothing is compared.
    ResourceTargets { expected_version: Option<u64> },
    /// Workflow #384 D2-S3 (D2 model §3.6, A-1): one record a run's resource adjustment wrote
    /// from the key's active record, which the `fact.published` at ledger sequence
    /// `base_sequence` carried. Under `fact_write_gate` the record is refused when another
    /// record of the key has replaced that one since.
    ResourceAdjustment { base_sequence: u64 },
    /// SCH-M ED-2 (§3.4 D-14): the Runtime's own write of one instance's `health.run_duration`
    /// record at a settlement, the key's only entry.
    RunDuration,
    /// UPD-1 (design-upd1 §3.3): the Runtime's own write of one instance's
    /// `health.application.update_required`, the key's only entry.
    ApplicationUpdate,
    /// #479 PERSON: the Runtime's own write of one instance's
    /// `health.application.person_required`, the key's only entry.
    PersonRequired,
    /// MAINT-HOLD: the Runtime's own write of one instance's `health.application.maintenance`,
    /// the key's only entry.
    Maintenance,
    /// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings"): the Runtime's own
    /// write of one list reading's `record_list` under `inventory.list.`, the prefix's only entry.
    ListReading,
    /// Workflow #455 RR2 (`contracts/instance-fact-store.md`, "Goal records facts"): the goal
    /// edit's (`EditGoal`) write of one instance's `session.goal_records` record, the key's only
    /// entry. A record equal to the active one is a replay, as a resource target policy's is; the
    /// edit compares its version itself, before it composes the record.
    GoalRecords,
    /// #503 ISO-A (the coordinator's ruling 3; `contracts/instance-fact-store.md`, "Backend
    /// self-check availability"): the Runtime's own record of one instance's
    /// `session.instance.available` (`publish_policy_instance_availability`). Under
    /// `fact_write_gate` its observation is raised to one millisecond after what the store holds
    /// for the key when it is not later (two writes in one millisecond, a wall clock stepped
    /// back), and it is judged at that observation (`observed_after_stored`).
    RuntimeAvailability,
    /// Workflow #522 BOOK-B1 (`contracts/instance-fact-store.md`, "Resource book facts"): the
    /// Runtime's own write of one instance's resource book `session.book`
    /// (`HostShared::write_resource_book`), the key's only entry. Its observation is raised and
    /// judged as `RuntimeAvailability`'s, so a second write in one millisecond is taken. This slice
    /// has no writer outside tests.
    ResourceBook,
    /// Workflow #522 C3: a verified display factor, written only inside the run.
    DisplayCalibration,
}

/// #503 ISO-A (the coordinator's ruling 3): `record`, the Runtime's own availability record, is
/// raised to one millisecond after the latest observation `facts` holds for its scope and key
/// (its active record's, else the key's latest, which an invalidation keeps) when its own is not
/// later, so the store's rule that a record of another source snapshot must be newer takes it.
/// A record of the active record's own source snapshot is left as it is: the store replays or
/// refuses it by its rule as before. Returns the record's observation, which it is judged at.
fn observed_after_stored(facts: &InstanceFactStore, record: &mut FactRecord) -> u64 {
    let active = facts.active_record(&record.scope, &record.key);
    let same_snapshot =
        active.is_some_and(|active| active.source_snapshot_id == record.source_snapshot_id);
    let stored = active
        .map(|active| active.observed_at_unix_ms)
        .max(facts.latest_observed_unix_ms(&record.scope, &record.key));
    if let Some(stored) = stored.filter(|_| !same_snapshot) {
        record.observed_at_unix_ms = record.observed_at_unix_ms.max(stored.saturating_add(1));
    }
    record.observed_at_unix_ms
}

/// Where one publication landed: the event that holds its records, the sequence of the
/// record active before it (resource target policies only) and whether nothing was appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FactPublication {
    pub(super) event_id: EventId,
    pub(super) sequence: u64,
    pub(super) previous_version: Option<u64>,
    pub(super) replayed: bool,
}

impl HostShared {
    pub(super) fn publish_fact(&self, record: FactRecord) -> RuntimeHostResult<EventId> {
        self.publish_facts(
            actingcommand_contract::FactObservation {
                records: vec![record],
            },
            None,
            FactPublicationPurpose::Ordinary,
        )
        .map(|publication| publication.event_id)
    }

    /// Seeds the policy instance facts from the configured policy inputs (Workflow #313
    /// item 4): for every configured instance, `session.instance.available`,
    /// `session.instance.capabilities` and `session.instance.preferred_tasks`, each with
    /// scope = that instance. A record's `source_snapshot_id` is a stable hash of the
    /// instance alias, the key and the configured value: a key whose stored record already
    /// carries that id is already published and appends nothing (its content is verified
    /// against the configured value); otherwise the seed is a new observation at the host
    /// clock. Any refusal is returned to the caller, which fails startup. The
    /// `session.instance.available` seed of a device self-checked instance is left to its
    /// connection preparation phase (Workflow #317 sc3).
    pub(super) fn seed_policy_instance_facts(&self) -> RuntimeHostResult<()> {
        let Some(inputs) =
            lock(&self.policy_inputs, HostLocation::SeedPolicyInstanceFacts)?.clone()
        else {
            return Ok(());
        };
        for instance in inputs.instance_seeds() {
            self.seed_policy_instance_facts_of(instance)?;
        }
        Ok(())
    }

    /// Workflow #513 B1-1b: [`Self::seed_policy_instance_facts`]'s step for one configured
    /// instance, which an instance added while the Runtime runs takes too
    /// ([`Self::seed_policy_instance_facts_with`]).
    pub(super) fn seed_policy_instance_facts_of(
        &self,
        instance: &InstanceSnapshot,
    ) -> RuntimeHostResult<()> {
        // Workflow #317 sc3: a device self-checked instance's availability is its seed and its
        // self-check; its startup preparation phase publishes it, so seeding it here too would
        // only add a record the preparation withdraws at once.
        let self_checked = lock(
            &self.registered_instances,
            HostLocation::SeedPolicyInstanceFacts,
        )?
        .values()
        .any(|registered| {
            registered.instance_alias == instance.instance_id && registered.device_self_checked()
        });
        self.seed_policy_instance_facts_with(instance, self_checked)
    }

    /// Workflow #513 B1-1b: [`Self::seed_policy_instance_facts_of`] with whether the instance is
    /// device self-checked given (`self_checked`), so an instance added while the Runtime runs is
    /// seeded before it is registered (the coordinator's ruling: an evaluation sees all of the
    /// instance or none of it). The seeds name the instance by its alias alone.
    pub(super) fn seed_policy_instance_facts_with(
        &self,
        instance: &InstanceSnapshot,
        self_checked: bool,
    ) -> RuntimeHostResult<()> {
        let scope = FactScope::Instance {
            instance_id: instance.instance_id.clone(),
        };
        for (key, value) in policy_instance_seeds(instance, self_checked) {
            let digest = policy_instance_seed_digest(&instance.instance_id, key, &value)?;
            let source_snapshot_id = format!("snapshot:policy-config:{digest}");
            let content = FactContent::Inline { value };
            let already_published = {
                let _gate = lock(&self.fact_write_gate, HostLocation::SeedPolicyInstanceFacts)?;
                let stored = lock(&self.facts, HostLocation::SeedPolicyInstanceFacts)?;
                match stored.active_record(&scope, key) {
                    Some(existing) if existing.source_snapshot_id == source_snapshot_id => {
                        if existing.content != content {
                            return Err(RuntimeHostError::fatal(
                                HostCode::PolicyInstanceSeedIdentityConflict,
                                HostLocation::SeedPolicyInstanceFacts,
                                RuntimeErrorCode::RuntimeHalted,
                            ));
                        }
                        true
                    }
                    _ => false,
                }
            };
            if already_published {
                continue;
            }
            self.publish_fact(policy_instance_seed_record(
                &scope,
                key,
                content,
                source_snapshot_id,
                digest,
                self.clock.sample()?.unix_ms,
            ))?;
        }
        Ok(())
    }

    /// Workflow #513 B1-1b (`instance_add.rs`; the coordinator's ruling: every record an apply
    /// writes is built and checked before the first is written): the seeds an apply publishes for
    /// the instance `instance` adds (device self-checked when `self_checked`), its policy instance
    /// seeds and its application update seed, each built as its seed builds it and checked as a
    /// publication checks a record before anything is written: as an observation
    /// ([`actingcommand_contract::FactObservation::validate`]), and of no key the configured
    /// policy facts of the applied file's inputs (`inputs`) also declare for its scope
    /// (`policy_fact_authority_conflict`). The refusal's code, `None` when every seed fits;
    /// nothing is written. What only the store can answer at the write (the scope's bound, a
    /// record of another snapshot already active) is not checked here: a start of the file meets
    /// it at the same write.
    pub(super) fn refused_seed_of(
        &self,
        instance: &InstanceSnapshot,
        self_checked: bool,
        inputs: Option<&PolicyInputSnapshot>,
    ) -> RuntimeHostResult<Option<Code>> {
        let scope = FactScope::Instance {
            instance_id: instance.instance_id.clone(),
        };
        let observed_at_unix_ms = self.clock.sample()?.unix_ms;
        let mut records = Vec::new();
        for (key, value) in policy_instance_seeds(instance, self_checked) {
            let digest = policy_instance_seed_digest(&instance.instance_id, key, &value)?;
            records.push(policy_instance_seed_record(
                &scope,
                key,
                FactContent::Inline { value },
                format!("snapshot:policy-config:{digest}"),
                digest,
                observed_at_unix_ms,
            ));
        }
        records.push(super::application_update::application_update_seed_record(
            &instance.instance_id,
        )?);
        // MAINT-HOLD: and its maintenance seed.
        records.push(super::maintenance_hold::maintenance_seed_record(
            &instance.instance_id,
        )?);
        for record in records {
            let declared = inputs.is_some_and(|inputs| {
                inputs.facts().facts.iter().any(|fact| {
                    fact.scope == crate::fact_store::policy_scope(&record.scope)
                        && fact.fact_key == record.key
                })
            });
            if declared {
                return Ok(Some(HostCode::PolicyFactAuthorityConflict.code()));
            }
            let observation = actingcommand_contract::FactObservation {
                records: vec![record],
            };
            if let Err(error) = observation.validate() {
                return Ok(Some(error.code()));
            }
        }
        Ok(None)
    }

    pub(super) fn fact_scope_instances(
        &self,
        scope: &actingcommand_contract::FactScope,
    ) -> RuntimeHostResult<Vec<InstanceId>> {
        let inputs = lock(&self.policy_inputs, HostLocation::BindFactScope)?;
        let registered = lock(&self.registered_instances, HostLocation::BindFactScope)?;
        Ok(registered
            .values()
            .filter(|instance| match scope {
                actingcommand_contract::FactScope::Instance { instance_id } => {
                    instance_id == &instance.instance_alias
                }
                _ => inputs.as_ref().is_some_and(|inputs| {
                    inputs.facts().instances.iter().any(|context| {
                        context.instance_id == instance.instance_alias
                            && scope.matches(&InstanceFactContext {
                                instance_id: context.instance_id.clone(),
                                server_id: context.server_id.clone(),
                                game_id: context.game_id.clone(),
                            })
                    })
                }),
            })
            .map(|instance| instance.instance_id)
            .collect())
    }

    pub(super) fn publish_facts(
        &self,
        observation: actingcommand_contract::FactObservation,
        source_request: Option<&ValidatedRuntimeRequest<'_>>,
        purpose: FactPublicationPurpose,
    ) -> RuntimeHostResult<FactPublication> {
        let result: RuntimeHostResult<FactPublication> = (|| {
            // Workflow #411 B15 R5: `session.dispatch.` holds a run's read-only parameters,
            // which exist only as an overlay of its snapshots; no origin publishes under it.
            if let Some(record) = observation.records.iter().find(|record| {
                record
                    .key
                    .starts_with(actingcommand_execution_kernel::RUN_PARAMETERS_KEY_PREFIX)
            }) {
                let fact_key = record.key.clone();
                return Err(RuntimeHostError::request(
                    crate::codes::RemedyHostCode::SessionDispatchKeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(fact_key.as_str())));
            }
            // SCH-M ED-2 (§3.4 D-14): the Runtime is the only writer of the run-duration
            // samples; any other publication of the key is refused before the gate.
            if purpose != FactPublicationPurpose::RunDuration
                && let Some(record) = observation
                    .records
                    .iter()
                    .find(|record| record.key == crate::run_duration::RUN_DURATION_FACT_KEY)
            {
                let fact_key = record.key.clone();
                return Err(RuntimeHostError::request(
                    crate::codes::RunDurationCode::KeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(fact_key.as_str())));
            }
            // UPD-1 (design §3.3): the Runtime is the only writer of the application update
            // fact; any other publication of the key is refused before the gate.
            if purpose != FactPublicationPurpose::ApplicationUpdate
                && let Some(record) = observation.records.iter().find(|record| {
                    record.key == crate::application_update::APPLICATION_UPDATE_FACT_KEY
                })
            {
                let fact_key = record.key.clone();
                return Err(RuntimeHostError::request(
                    crate::codes::ApplicationUpdateCode::KeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(fact_key.as_str())));
            }
            // #479 PERSON: the Runtime is the only writer of the person required fact; any other
            // publication of the key is refused before the gate, so only a person's resume of the
            // instance lets its wait go.
            if purpose != FactPublicationPurpose::PersonRequired
                && let Some(record) = observation
                    .records
                    .iter()
                    .find(|record| record.key == crate::person_required::PERSON_REQUIRED_FACT_KEY)
            {
                let fact_key = record.key.clone();
                return Err(RuntimeHostError::request(
                    crate::codes::PersonRequiredCode::KeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(fact_key.as_str())));
            }
            // MAINT-HOLD: the Runtime is the only writer of the maintenance fact; any other
            // publication of the key is refused before the gate.
            if purpose != FactPublicationPurpose::Maintenance
                && let Some(record) = observation
                    .records
                    .iter()
                    .find(|record| record.key == crate::maintenance::MAINTENANCE_FACT_KEY)
            {
                let fact_key = record.key.clone();
                return Err(RuntimeHostError::request(
                    crate::codes::MaintenanceCode::KeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(fact_key.as_str())));
            }
            // Workflow #522 BOOK-B1: the Runtime is the only writer of an instance's resource book;
            // any other publication of the key, from every origin, is refused before the gate.
            if purpose != FactPublicationPurpose::ResourceBook
                && let Some(record) = observation
                    .records
                    .iter()
                    .find(|record| record.key == actingcommand_contract::RESOURCE_BOOK_FACT_KEY)
            {
                let fact_key = record.key.clone();
                return Err(RuntimeHostError::request(
                    crate::codes::ResourceBookCode::KeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(fact_key.as_str())));
            }
            if purpose != FactPublicationPurpose::DisplayCalibration
                && observation
                    .records
                    .iter()
                    .any(|r| r.key == crate::display_calibration::KEY)
            {
                return Err(RuntimeHostError::request(
                    actingcommand_display_adapter::DisplayCode::CalibrationKeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(crate::display_calibration::KEY)));
            }
            // Workflow #428 S168-4: only a list reading writes under `inventory.list.`; every
            // other publication of such a key, from every origin, is refused before the gate.
            if purpose != FactPublicationPurpose::ListReading
                && let Some(record) = observation
                    .records
                    .iter()
                    .find(|record| actingcommand_contract::is_list_reading_key(&record.key))
            {
                let fact_key = record.key.clone();
                return Err(RuntimeHostError::request(
                    HostCode::ListReadingKeyReserved,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.fact_key(fact_key.as_str())));
            }
            // Workflow #455 RR2: the goal records key has one formal entry, the goal edit; any
            // other publication of it is refused before the gate, as one of the resource target
            // policy key is (below).
            if purpose != FactPublicationPurpose::GoalRecords
                && observation
                    .records
                    .iter()
                    .any(|record| record.key == GOAL_RECORDS_FACT_KEY)
            {
                return Err(RuntimeHostError::request(
                    HostCode::GoalRecordsFormalEntryRequired,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                ));
            }
            // Workflow #308 RT-S1a: the resource target policy key has one formal entry.
            match purpose {
                FactPublicationPurpose::Ordinary
                | FactPublicationPurpose::RunDuration
                | FactPublicationPurpose::ApplicationUpdate
                | FactPublicationPurpose::PersonRequired
                | FactPublicationPurpose::Maintenance
                | FactPublicationPurpose::ListReading
                | FactPublicationPurpose::GoalRecords
                | FactPublicationPurpose::RuntimeAvailability
                | FactPublicationPurpose::ResourceBook
                | FactPublicationPurpose::DisplayCalibration
                | FactPublicationPurpose::ResourceAdjustment { .. } => {
                    if observation
                        .records
                        .iter()
                        .any(|record| record.key == RESOURCE_TARGETS_FACT_KEY)
                    {
                        return Err(RuntimeHostError::request(
                            HostCode::ResourceTargetsFormalEntryRequired,
                            ContractLocation::PublishFacts,
                            RuntimeErrorCode::InvalidRequest,
                        ));
                    }
                }
                FactPublicationPurpose::ResourceTargets { .. } => {
                    if !matches!(
                        observation.records.as_slice(),
                        [record] if record.key == RESOURCE_TARGETS_FACT_KEY
                            && matches!(record.scope, FactScope::Instance { .. })
                    ) {
                        return Err(RuntimeHostError::fatal(
                            HostCode::ResourceTargetsRecordInvalid,
                            ContractLocation::PublishFacts,
                            RuntimeErrorCode::RuntimeHalted,
                        ));
                    }
                }
            }
            // A priority offset (Workflow #308 slice 4a-2) names a task of the scheduling
            // identifier charset, holds an inline integer within ±1 000 000 milli, and is never
            // invalidated by events (its lifetime is the publisher's TTL).
            for record in &observation.records {
                if let Some(task_id) = priority_offset_task_id(&record.key)
                    && (!valid_priority_offset_task_id(task_id)
                        || priority_offset_milli(record).is_none()
                        || !record.invalidate_on.is_empty())
                {
                    return Err(RuntimeHostError::request(
                        SharedCode::PriorityOffsetInvalid,
                        ContractLocation::PublishFacts,
                        RuntimeErrorCode::InvalidRequest,
                    ));
                }
            }
            // Workflow #411 B15 R6 (model-b15 §5.1): a write of the remedy choices is checked
            // whole before the fact write gate; a refusal appends nothing.
            for record in &observation.records {
                if record.key == actingcommand_contract::REMEDY_CHOICES_FACT_KEY {
                    self.check_remedy_choices(record)?;
                }
            }
            // Workflow #429 R-8 (`instance-fact-store.md`, "Pack schedule facts"): a published
            // pack schedule list is checked whole before the fact write gate; a refusal
            // (`session_pack_schedule_invalid`) appends nothing.
            for record in &observation.records {
                if record.key == crate::pack_schedule::PACK_SCHEDULE_FACT_KEY {
                    crate::pack_schedule::check_record(record)
                        .map_err(|refusal| refusal.into_error(ContractLocation::PublishFacts))?;
                }
            }
            // An observation of a family with the origin exception (priority offsets, remedy
            // choices, Workflow #429 R-8: the pack schedule), a resource target policy and
            // (Workflow #455 RR2) a goal records record keep their request's origin on the
            // `fact.published` event, so the ledger shows who set them; every other publication
            // stays a Runtime fact-store event.
            let origin = match source_request {
                Some(request)
                    if matches!(
                        purpose,
                        FactPublicationPurpose::ResourceTargets { .. }
                            | FactPublicationPurpose::GoalRecords
                    ) || (!observation.records.is_empty()
                        && observation.records.iter().all(|record| {
                            actingcommand_contract::fact_key_family(&record.key)
                                .takes_origin_exception()
                        })) =>
                {
                    (request.source(), request.actor())
                }
                _ => (EventSource::Runtime, EventActor::Runtime),
            };
            let _gate = lock(&self.fact_write_gate, ContractLocation::PublishFact)?;
            self.publish_facts_under_gate(observation, source_request, purpose, origin)
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// The part of [`Self::publish_facts`] that runs under `fact_write_gate`, which the caller
    /// holds, after the checks made before the gate: the store is synchronized, the observation
    /// previewed against it and appended as one `fact.published` with `origin` (its source and
    /// actor). Workflow #429 R-8: an `EditPackSchedule` reads the scope's list and writes the
    /// edited one in one hold of the gate through it. A fatal failure is the caller's to mark.
    pub(super) fn publish_facts_under_gate(
        &self,
        mut observation: actingcommand_contract::FactObservation,
        source_request: Option<&ValidatedRuntimeRequest<'_>>,
        purpose: FactPublicationPurpose,
        origin: (EventSource, EventActor),
    ) -> RuntimeHostResult<FactPublication> {
        let (event_source, event_actor) = origin;
        self.synchronize_fact_store_under_gate()?;
        // Workflow #498: an instance at or past its warning share is said so before the store can
        // refuse it anything (once after a start, or after a change no publication made).
        self.report_fact_capacity_under_gate()?;
        // Workflow #384 D2-S3: the adjustment's base is read and its record written in
        // this one hold of the gate.
        if let FactPublicationPurpose::ResourceAdjustment { base_sequence } = purpose {
            let facts = lock(&self.facts, ContractLocation::PublishFact)?;
            let current = match observation.records.as_slice() {
                [record] => facts
                    .active_revision(&record.scope, &record.key)
                    .map(|(_, sequence, _)| sequence),
                _ => None,
            };
            if current != Some(base_sequence) {
                return Err(RuntimeHostError::request(
                    HostCode::FactObservationVersionConflict,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                ));
            }
        }
        let now = self.clock.sample()?.unix_ms;
        // #503 ISO-A (the coordinator's ruling 3): the Runtime's own availability record follows
        // what the store holds for its key, read in this hold of the gate, which every writer of
        // a fact takes, and is judged at its own observation: one a clock that has not moved past
        // the stored one (or has stepped back) leaves ahead of `now`. Workflow #522 BOOK-B1: so is
        // the Runtime's own write of a resource book or calibration, observed at max(the
        // clock, stored observation + 1). Other publications are judged at `now`.
        let now = if matches!(
            purpose,
            FactPublicationPurpose::RuntimeAvailability
                | FactPublicationPurpose::ResourceBook
                | FactPublicationPurpose::DisplayCalibration
        ) {
            let facts = lock(&self.facts, ContractLocation::PublishFact)?;
            observation
                .records
                .iter_mut()
                .map(|record| observed_after_stored(&facts, record))
                .fold(now, u64::max)
        } else {
            now
        };
        // A resource target policy equal to the active, unexpired one is a replay: the
        // active revision answers and nothing is appended. Workflow #455 RR2: so is a goal
        // records record equal to the active one (it has no expiry); its edit compared the
        // page's version before it composed the record, so no version is compared here.
        let mut previous_version = None;
        let replayable = match purpose {
            FactPublicationPurpose::ResourceTargets { expected_version } => Some(expected_version),
            FactPublicationPurpose::GoalRecords => Some(None),
            FactPublicationPurpose::Ordinary
            | FactPublicationPurpose::ResourceAdjustment { .. }
            | FactPublicationPurpose::RunDuration
            | FactPublicationPurpose::ApplicationUpdate
            | FactPublicationPurpose::PersonRequired
            | FactPublicationPurpose::Maintenance
            | FactPublicationPurpose::ListReading
            | FactPublicationPurpose::RuntimeAvailability
            | FactPublicationPurpose::ResourceBook
            | FactPublicationPurpose::DisplayCalibration => None,
        };
        if let Some(expected_version) = replayable {
            let record = &observation.records[0];
            let facts = lock(&self.facts, ContractLocation::PublishFact)?;
            let active = facts.active_revision(&record.scope, &record.key);
            // Workflow #455 T1-R: `expected_version` is compared in this hold of the gate, before
            // the replay, as `EditPackSchedule` compares its list's: the version is the active
            // record's sequence, `0` without one; another is refused and nothing is appended.
            // Workflow #455 G-R2a: the version compared is the version `ResourceTargetView`
            // answers, in every state: `0` when the read shows no `active` (no record, a
            // withdrawal, a v3 record of entries alone), judged by the read's own reading.
            if let Some(expected) = expected_version {
                let current_version = active
                    .as_ref()
                    .filter(|(stored, _, _)| !resource_targets_without_active(stored, now))
                    .map_or(0, |(_, sequence, _)| *sequence);
                if expected != current_version {
                    return Err(RuntimeHostError::request(
                        HostCode::FactObservationVersionConflict,
                        ContractLocation::ApplyResourceTargets,
                        RuntimeErrorCode::InvalidRequest,
                    )
                    .with_outcome_values(|outcome| {
                        outcome
                            .fact_key(RESOURCE_TARGETS_FACT_KEY)
                            .current_version(current_version)
                    }));
                }
            }
            if let Some((active, sequence, event_id)) = active {
                if active.resource_bundle_hash == record.resource_bundle_hash
                    && !active.is_expired(now)
                {
                    return Ok(FactPublication {
                        event_id,
                        sequence,
                        previous_version: Some(sequence),
                        replayed: true,
                    });
                }
                previous_version = Some(sequence);
            }
        }
        // Workflow #503 FACT-R: a scope the publication's new keys would take past its bound takes
        // them in the room of its records that expired more than seven days ago, when those cover
        // it; the check counts that room, and the records are written below, after every other
        // check of the publication has passed. Fix round 1 (review F1): the keys the active
        // catalog's conditions read are not taken; a plan that needs room reads their set as the
        // last activation left it (a leaf lock, never `policy`).
        let (preview, reclamation) = {
            let facts = lock(&self.facts, ContractLocation::PublishFact)?;
            let reclamation =
                facts.plan_expiry_reclamation(&observation, now, || self.catalog_read_facts())?;
            let freed = reclamation
                .as_ref()
                .map_or(0, crate::fact_store::ExpiryReclamation::freed);
            let preview =
                facts.preview_observation_freeing(&observation, now, &self.ledger, freed)?;
            (preview, reclamation)
        };
        if let Some(event_id) = preview {
            let record = &observation.records[0];
            let facts = lock(&self.facts, ContractLocation::PublishFact)?;
            let (_, sequence, _) = facts
                .active_revision(&record.scope, &record.key)
                .filter(|(_, _, active_event)| *active_event == event_id)
                .ok_or_else(|| {
                    RuntimeHostError::fatal(
                        HostCode::FactPublicationSequenceMissing,
                        ContractLocation::PublishFacts,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
            return Ok(FactPublication {
                event_id,
                sequence,
                previous_version: Some(sequence),
                replayed: true,
            });
        }
        let scope = &observation.records[0].scope;
        let inputs = lock(&self.policy_inputs, HostLocation::BindFactScope)?;
        if inputs.as_ref().is_some_and(|inputs| {
            observation.records.iter().any(|record| {
                inputs.facts().facts.iter().any(|fact| {
                    fact.scope == crate::fact_store::policy_scope(&record.scope)
                        && fact.fact_key == record.key
                })
            })
        }) {
            return Err(policy_admission_request(
                HostCode::PolicyFactAuthorityConflict,
                ContractLocation::PublishFacts,
            ));
        }
        drop(inputs);
        let scope_instances = self.fact_scope_instances(scope)?;
        lock(&self.facts, HostLocation::ValidateFactInputBoundary)?
            .validate_input_boundaries(&observation.records[0], &scope_instances)?;
        if scope_instances.is_empty()
            && observation.records[0]
                .invalidate_on
                .iter()
                .any(|event| matches!(event, EventType::InputCommitted | EventType::InputFailed))
        {
            return Err(policy_admission_request(
                HostCode::FactInvalidationScopeUnbound,
                ContractLocation::PublishFacts,
            ));
        }
        let reclaiming = reclamation.map(|reclamation| (reclamation, observation.clone()));
        let payload =
            FactPayloadDraft::observation(observation, scope_instances, AuditInput::new())
                .map_err(|_| {
                    policy_admission_request(
                        HostCode::FactObservationInvalid,
                        ContractLocation::PublishFacts,
                    )
                })?;
        // Workflow #503 FACT-R: the room is reclaimed now, in this hold; the check then runs again
        // on the store that followed the records, without the room, and must pass.
        if let Some((reclamation, observation)) = &reclaiming {
            self.reclaim_expired_under_gate(reclamation, observation)?;
            lock(&self.facts, ContractLocation::PublishFact)?.preview_observation(
                observation,
                now,
                &self.ledger,
            )?;
        }
        let links = match source_request {
            Some(request) => self.events.request_links(request, None, None, None),
            None => self.events.system_links()?,
        };
        let event = self.append_event_under_fact_gate(
            EventSeverity::Info,
            event_source,
            OriginModule::FactStore,
            event_actor,
            links,
            payload,
        )?;
        self.synchronize_fact_store_under_gate()?;
        // Workflow #498: the publication that took an instance to its warning share says so.
        self.report_fact_capacity_under_gate()?;
        Ok(FactPublication {
            event_id: *event.event_id(),
            sequence: event.sequence(),
            previous_version,
            replayed: false,
        })
    }

    /// Workflow #498 FACT-CAP (`contracts/instance-fact-store.md`, "Capacity ledger"): one Warning
    /// `runtime.failed` `fact_store_capacity_share_reached` (`instance_id` the alias, `count` its
    /// own active facts, `limit_count` its bound) under the instance's links (system links alone
    /// for an alias no registered instance has) for each instance the store reports as having
    /// reached its warning share, once per episode; handed to the daemon's log too. The caller
    /// holds `fact_write_gate`: the records are appended under it and the store follows them. A
    /// failed append fails the publication as every ledger write does.
    fn report_fact_capacity_under_gate(&self) -> RuntimeHostResult<()> {
        let due = lock(&self.facts, ContractLocation::PublishFacts)?.capacity_warnings_due();
        if due.is_empty() {
            return Ok(());
        }
        for (alias, count) in due {
            let registered = lock(&self.registered_instances, HostLocation::BindFactScope)?
                .values()
                .find(|instance| instance.instance_alias == alias)
                .map(RegisteredInstance::instance_id);
            let links = match registered {
                Some(instance_id) => self
                    .events
                    .system_links()?
                    .with_instance_id(self.events.issuer().issue_registered_instance(instance_id)),
                None => self.events.system_links()?,
            };
            let outcome = Outcome::new(FactCapacityCode::ShareReached)
                .operation(ContractLocation::PublishFacts)
                .instance_id(alias.as_str())
                .count(u32::try_from(count).unwrap_or(u32::MAX))
                .limit_count(u32::try_from(MAX_INSTANCE_FACTS).unwrap_or(u32::MAX));
            self.append_event_under_fact_gate(
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::NotPerformed,
                    outcome.clone(),
                    DiagnosticDetailDraft::new(
                        "instance_fact_store",
                        HostLocation::CommitFact,
                        "runtime_host",
                        ContractLocation::PublishFacts.as_str(),
                    ),
                    AuditInput::new(),
                ),
            )?;
            self.fatal.report_warning(&outcome);
        }
        self.synchronize_fact_store_under_gate()
    }

    /// Workflow #503 FACT-R (`contracts/instance-fact-store.md`, "Expiry reclamations"): the
    /// records of `reclamation`, planned for `observation`, written in the caller's hold of
    /// `fact_write_gate` before the publication that needs their room. Fix round 1 (review F3):
    /// first one Warning `runtime.failed` `fact_store_expired_facts_reclaimed` is drafted under the
    /// system links (`instance_id` the alias, or `server` or `game`, the scope's id; `count` the
    /// records the plan reclaims; `limit_count` the scope's bound), nothing written; the plan is
    /// made again at the warning's own time and must be the same
    /// (`InstanceFactStore::confirm_expiry_reclamation`), or nothing is written and the publication
    /// is refused as one with too few candidates. Then the warning is appended, the store follows
    /// it and the invalidations it derives by the ordinary rule are written; then, per record in
    /// the plan's order, one `fact.invalidated` whose trigger is the warning and whose time is the
    /// record's own expiry, with its State tombstone in one transaction, the store following each.
    /// Each record stands on its own: a failure stops the reclamation there and the publication is
    /// not appended; a start loads what was written. Fix round 1 (review F2): the daemon's log line
    /// follows the invalidations, with how many were written.
    fn reclaim_expired_under_gate(
        &self,
        reclamation: &crate::fact_store::ExpiryReclamation,
        observation: &actingcommand_contract::FactObservation,
    ) -> RuntimeHostResult<()> {
        let outcome = |count: usize| {
            let outcome = Outcome::new(FactCapacityCode::ExpiredFactsReclaimed)
                .operation(ContractLocation::PublishFacts);
            let outcome = match reclamation.scope() {
                FactScope::Instance { instance_id } => outcome.instance_id(instance_id.as_str()),
                FactScope::Server { server_id } => outcome.server(server_id.as_str()),
                FactScope::Game { game_id } => outcome.game(game_id.as_str()),
            };
            outcome
                .count(u32::try_from(count).unwrap_or(u32::MAX))
                .limit_count(u32::try_from(reclamation.bound()).unwrap_or(u32::MAX))
        };
        let draft = self.events.draft(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.events.system_links()?,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome(reclamation.records().len()),
                DiagnosticDetailDraft::new(
                    "instance_fact_store",
                    HostLocation::CommitFact,
                    "runtime_host",
                    ContractLocation::PublishFacts.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        let draft = self.events.sanitize(draft)?;
        lock(&self.facts, ContractLocation::PublishFacts)?.confirm_expiry_reclamation(
            observation,
            reclamation,
            draft.timestamp_unix_ms(),
        )?;
        let warning = self
            .ledger
            .append(draft)
            .map_err(|error| ledger_error_caused_by(HostLocation::AppendRuntimeEvent, &error))?;
        // Workflow #383 AO-7: the committed warning's wake reaches the driver from here. It has
        // no instance link and no device detail, so no other step of a Runtime record's append
        // applies to it.
        self.policy_wakes.raise(warning.event_type());
        self.synchronize_fact_store_under_gate()?;
        let mut written = 0_usize;
        let reclaimed = (|| -> RuntimeHostResult<()> {
            for (key, published_sequence) in reclamation.records() {
                let (data, work) = lock(&self.facts, ContractLocation::PublishFacts)?
                    .prepare_expiry_reclamation(
                        &self.ledger,
                        reclamation.scope(),
                        key,
                        *published_sequence,
                        &warning,
                    )?;
                let draft = self.events.draft(
                    EventSeverity::Info,
                    EventSource::Runtime,
                    OriginModule::FactStore,
                    EventActor::Runtime,
                    self.events.system_links()?,
                    FactPayloadDraft::invalidated(data, AuditInput::new()),
                )?;
                let draft = self.events.sanitize(draft)?;
                let persisted = self
                    .ledger
                    .append_transaction(draft, Box::new(work))
                    .map_err(crate::fact_store::fact_transaction_error)?;
                written += 1;
                // Workflow #383 AO-7: a committed invalidation changes the instance fact store.
                self.policy_wakes.raise(persisted.event_type());
                self.synchronize_fact_store_under_gate()?;
            }
            Ok(())
        })();
        self.fatal.report_warning(&outcome(written));
        reclaimed
    }

    /// Workflow #411 B15 R6 (model-b15 §5.1): the write rule of one `session.remedy.choices`
    /// record (`crate::remedy_choices`), against the packages the active catalog binds, read
    /// now, on the instances of the policy inputs its scope covers; a refusal is
    /// `session_remedy_choices_invalid`. Each lock is released before the next is taken.
    fn check_remedy_choices(&self, record: &FactRecord) -> RuntimeHostResult<()> {
        let instances = lock(&self.policy_inputs, ContractLocation::PublishFacts)?
            .as_ref()
            .map(|inputs| inputs.facts().instances.clone())
            .unwrap_or_default();
        let manifest = lock(&self.procedure_manifest, ContractLocation::PublishFacts)?.clone();
        let catalog = lock(self.policy()?, ContractLocation::PublishFacts)?.active_loaded();
        let now_unix_ms = self.clock.sample()?.unix_ms;
        crate::remedy_choices::check(
            record,
            catalog.as_ref().map(|catalog| catalog.compiled()),
            manifest.as_ref(),
            &instances,
            now_unix_ms,
        )
        .map_err(crate::remedy_choices::Refusal::into_error)
    }

    /// Workflow #384 D2-S3 (D2 model §3.6): `key`'s active record in `scope`, with the ledger
    /// sequence and the id of the `fact.published` that carried it, read under
    /// `fact_write_gate`; `None` when the key has none.
    pub(super) fn active_fact_revision(
        &self,
        scope: &FactScope,
        key: &str,
    ) -> RuntimeHostResult<Option<(FactRecord, u64, EventId)>> {
        let result: RuntimeHostResult<Option<(FactRecord, u64, EventId)>> = (|| {
            let _gate = lock(&self.fact_write_gate, HostLocation::PublishResourceReadings)?;
            self.synchronize_fact_store_under_gate()?;
            Ok(lock(&self.facts, HostLocation::PublishResourceReadings)?
                .active_revision(scope, key)
                .map(|(record, sequence, event_id)| (record.clone(), sequence, event_id)))
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Workflow #384 D2-S3 (D2 model §3.6): drops `key`'s active record in `scope`, published at
    /// ledger sequence `base_sequence`, because a run confirmed an operation that declares an
    /// adjustment of the key and read no new value: one `fact.invalidated` under
    /// `fact_write_gate`, whose trigger is that step's `task.step_finished`, the event at
    /// `trigger_sequence`. A key without an active record is left as it is; another record than
    /// that one is refused (`fact_observation_version_conflict`).
    pub(super) fn invalidate_adjusted_fact(
        &self,
        scope: &FactScope,
        key: &str,
        base_sequence: u64,
        trigger_sequence: u64,
    ) -> RuntimeHostResult<()> {
        let result: RuntimeHostResult<()> = (|| {
            let _gate = lock(&self.fact_write_gate, HostLocation::PublishResourceReadings)?;
            self.synchronize_fact_store_under_gate()?;
            let prepared = {
                let facts = lock(&self.facts, HostLocation::PublishResourceReadings)?;
                if facts.active_revision(scope, key).is_none() {
                    return Ok(());
                }
                facts.prepare_adjustment_invalidation(
                    &self.ledger,
                    scope,
                    key,
                    base_sequence,
                    trigger_sequence,
                )?
            };
            let Some((data, work)) = prepared else {
                return Err(RuntimeHostError::request(
                    HostCode::FactObservationVersionConflict,
                    ContractLocation::PublishFacts,
                    RuntimeErrorCode::InvalidRequest,
                ));
            };
            let draft = self.events.draft(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::FactStore,
                EventActor::Runtime,
                self.events.system_links()?,
                FactPayloadDraft::invalidated(data, AuditInput::new()),
            )?;
            let draft = self.events.sanitize(draft)?;
            let persisted = self
                .ledger
                .append_transaction(draft, Box::new(work))
                .map_err(crate::fact_store::fact_transaction_error)?;
            // Workflow #383 AO-7: a committed invalidation changes the instance fact store.
            self.policy_wakes.raise(persisted.event_type());
            self.synchronize_fact_store_under_gate()
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Workflow #317 sc2: publishes `session.instance.available = false` for one configured
    /// policy instance because its self-check does not pass, through the seed's publisher
    /// ([`Self::publish_fact`]) and scope. The record differs from the seed only in
    /// `source_detector` `runtime.backend-selfcheck` and `source_snapshot_id`
    /// `backend_selfcheck:<cause>`, `<cause>` being `<entry>:<generation>` of the recorded open
    /// or `unchecked` (sc3); `resource_bundle_hash` is the seed digest of the value `false`.
    pub(super) fn publish_backend_selfcheck_unavailable(
        &self,
        instance_alias: &str,
        cause: &str,
    ) -> RuntimeHostResult<()> {
        self.publish_policy_instance_availability(
            instance_alias,
            false,
            BACKEND_SELFCHECK_AVAILABILITY_DETECTOR,
            |_| format!("{BACKEND_SELFCHECK_AVAILABILITY_SNAPSHOT_PREFIX}{cause}"),
        )
    }

    /// Workflow #398 RD-1b (model-398 v1.1 §3.6): withdraws the policy availability of a
    /// handset instance for its device link's `state` (`device_link:<state>`), through
    /// [`Self::publish_fact`].
    pub(super) fn publish_device_link_unavailable(
        &self,
        instance_alias: &str,
        state: &str,
    ) -> RuntimeHostResult<()> {
        self.publish_policy_instance_availability(
            instance_alias,
            false,
            DEVICE_LINK_AVAILABILITY_DETECTOR,
            |_| format!("{DEVICE_LINK_AVAILABILITY_SNAPSHOT_PREFIX}{state}"),
        )
    }

    /// Workflow #489 AVAIL-1: whether `record` is a withdrawal (`false`) the backend self-check
    /// gate published, whatever its cause.
    pub(super) fn withdrawn_by_selfcheck_gate(record: &FactRecord) -> bool {
        record.source_detector == BACKEND_SELFCHECK_AVAILABILITY_DETECTOR
            && record
                .source_snapshot_id
                .starts_with(BACKEND_SELFCHECK_AVAILABILITY_SNAPSHOT_PREFIX)
            && matches!(
                record.content,
                FactContent::Inline {
                    value: ContractFactValue::Boolean(false)
                }
            )
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.2): whether `record` is a withdrawal the device
    /// link published, whatever its state.
    pub(super) fn withdrawn_by_device_link(record: Option<&FactRecord>) -> bool {
        record.is_some_and(|record| {
            record.source_detector == DEVICE_LINK_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .starts_with(DEVICE_LINK_AVAILABILITY_SNAPSHOT_PREFIX)
        })
    }

    /// Workflow #398 RD-1b: whether `record` is a withdrawal for the device link's `state`.
    pub(super) fn withdrawn_for_device_link(record: Option<&FactRecord>, state: &str) -> bool {
        record.is_some_and(|record| {
            record.source_detector == DEVICE_LINK_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .strip_prefix(DEVICE_LINK_AVAILABILITY_SNAPSHOT_PREFIX)
                    == Some(state)
                && matches!(
                    record.content,
                    FactContent::Inline {
                        value: ContractFactValue::Boolean(false)
                    }
                )
        })
    }

    /// Workflow #398 RD-5b (model-398 v1.1 §7.3-§7.6): withdraws the policy availability of a
    /// handset instance for its device-state `hold` (`device_state:<hold>`), through
    /// [`Self::publish_fact`].
    pub(super) fn publish_device_state_unavailable(
        &self,
        instance_alias: &str,
        hold: &str,
    ) -> RuntimeHostResult<()> {
        self.publish_policy_instance_availability(
            instance_alias,
            false,
            DEVICE_STATE_AVAILABILITY_DETECTOR,
            |_| format!("{DEVICE_STATE_AVAILABILITY_SNAPSHOT_PREFIX}{hold}"),
        )
    }

    /// Workflow #479 F-2: withdraws the policy availability of a handset whose device system this
    /// build has no backend for (`device_system:<system>`), through [`Self::publish_fact`];
    /// nothing publishes it again while the instance is such a handset.
    pub(super) fn publish_device_system_unavailable(
        &self,
        instance_alias: &str,
        system: actingcommand_contract::DeviceSystem,
    ) -> RuntimeHostResult<()> {
        self.publish_policy_instance_availability(
            instance_alias,
            false,
            DEVICE_SYSTEM_AVAILABILITY_DETECTOR,
            |_| {
                format!(
                    "{DEVICE_SYSTEM_AVAILABILITY_SNAPSHOT_PREFIX}{}",
                    system.as_str()
                )
            },
        )
    }

    /// Workflow #479 IOS-RUN: whether `record` is a withdrawal for a device system, of any system.
    /// A start of a build whose device system has every backend scheduling needs (an iOS handset
    /// since IOS-RUN) finds the one an earlier build wrote still in effect, and the self-check gate
    /// lifts it as it lifts its own once a preparation passed.
    pub(super) fn withdrawn_by_device_system(record: Option<&FactRecord>) -> bool {
        record.is_some_and(|record| {
            record.source_detector == DEVICE_SYSTEM_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .starts_with(DEVICE_SYSTEM_AVAILABILITY_SNAPSHOT_PREFIX)
        })
    }

    /// Workflow #479 F-2: whether `record` is the withdrawal for the device system `system`.
    pub(super) fn withdrawn_for_device_system(
        record: Option<&FactRecord>,
        system: actingcommand_contract::DeviceSystem,
    ) -> bool {
        record.is_some_and(|record| {
            record.source_detector == DEVICE_SYSTEM_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .strip_prefix(DEVICE_SYSTEM_AVAILABILITY_SNAPSHOT_PREFIX)
                    == Some(system.as_str())
                && matches!(
                    record.content,
                    FactContent::Inline {
                        value: ContractFactValue::Boolean(false)
                    }
                )
        })
    }

    /// Since 0.12.200: withdraws the policy availability of an instance whose emulator the start's
    /// discovery did not resolve, for `refusal` (`emulator_discovery:<its code>`), through
    /// [`Self::publish_fact`]; it stands until a start that resolves the emulator prepares the
    /// instance, or a changed entry gives it one (`instance_edit.rs`).
    pub(super) fn publish_emulator_unresolved_unavailable(
        &self,
        instance_alias: &str,
        refusal: &Outcome,
    ) -> RuntimeHostResult<()> {
        self.publish_policy_instance_availability(
            instance_alias,
            false,
            EMULATOR_DISCOVERY_AVAILABILITY_DETECTOR,
            |_| {
                format!(
                    "{EMULATOR_DISCOVERY_AVAILABILITY_SNAPSHOT_PREFIX}{}",
                    refusal.code()
                )
            },
        )
    }

    /// Since 0.12.200: whether `record` is a withdrawal for an emulator a start's discovery did
    /// not resolve, whatever the refusal. A start that resolves it finds the one an earlier start
    /// wrote still in effect.
    pub(super) fn withdrawn_by_emulator_discovery(record: Option<&FactRecord>) -> bool {
        record.is_some_and(|record| {
            record.source_detector == EMULATOR_DISCOVERY_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .starts_with(EMULATOR_DISCOVERY_AVAILABILITY_SNAPSHOT_PREFIX)
        })
    }

    /// Since 0.12.200: whether `record` is that withdrawal for the code of `refusal`.
    pub(super) fn withdrawn_for_emulator_discovery(
        record: Option<&FactRecord>,
        refusal: &Outcome,
    ) -> bool {
        record.is_some_and(|record| {
            record.source_detector == EMULATOR_DISCOVERY_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .strip_prefix(EMULATOR_DISCOVERY_AVAILABILITY_SNAPSHOT_PREFIX)
                    == Some(refusal.code().as_str())
                && matches!(
                    record.content,
                    FactContent::Inline {
                        value: ContractFactValue::Boolean(false)
                    }
                )
        })
    }

    /// Workflow #398 RD-5b: whether `record` is a withdrawal a device-state hold published,
    /// whatever the hold.
    pub(super) fn withdrawn_by_device_state(record: Option<&FactRecord>) -> bool {
        record.is_some_and(|record| {
            record.source_detector == DEVICE_STATE_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .starts_with(DEVICE_STATE_AVAILABILITY_SNAPSHOT_PREFIX)
        })
    }

    /// Workflow #398 RD-5b: whether `record` is a withdrawal for the device-state `hold`.
    pub(super) fn withdrawn_for_device_state(record: Option<&FactRecord>, hold: &str) -> bool {
        record.is_some_and(|record| {
            record.source_detector == DEVICE_STATE_AVAILABILITY_DETECTOR
                && record
                    .source_snapshot_id
                    .strip_prefix(DEVICE_STATE_AVAILABILITY_SNAPSHOT_PREFIX)
                    == Some(hold)
                && matches!(
                    record.content,
                    FactContent::Inline {
                        value: ContractFactValue::Boolean(false)
                    }
                )
        })
    }

    /// Workflow #469 H1 (register §1.397; the design's place 3): who withdrew the availability of
    /// an instance the policy projection found unavailable, read from `record`, the active
    /// `session.instance.available` record the projection resolved for it, and from
    /// `seed_available`, the instance's configured seed in the projection's inputs. A record
    /// holding `false` withdrew it. When the configured seed is `false` the word is `configured`,
    /// whichever publisher wrote that record (the start publishes no seed for an instance the
    /// backend self-check gates, and the gate withdraws it under its own source). Otherwise the
    /// record names its publisher: the configured seed (`configured`), the backend self-check
    /// gate (`self_check`: a self-check that failed, one not recorded yet or invalidated, a
    /// preparation step that failed, and a resource fence, which the gate withdraws under the
    /// same source), the device link (`device_link`, with the state its snapshot names) or the
    /// device state (`device_state`, with the hold its snapshot names), the start's discovery
    /// (`emulator_unresolved`, since 0.12.200, with the code its snapshot names), and any other publisher
    /// `other_publisher`. Without such a record the instance is unavailable because a policy
    /// instance fact is missing or unreadable (`facts_missing`).
    pub(super) fn availability_withdrawal(
        record: Option<&FactRecord>,
        seed_available: bool,
    ) -> crate::policy_host::AvailabilityWithdrawal {
        use crate::codes::{AvailabilitySource, DeviceHold};
        use actingcommand_contract::DeviceLinkState;
        let withdrawal = |source: AvailabilitySource| crate::policy_host::AvailabilityWithdrawal {
            source,
            device_link_state: None,
            device_hold: None,
            failure_code: None,
        };
        let Some(record) = record.filter(|record| {
            matches!(
                record.content,
                FactContent::Inline {
                    value: ContractFactValue::Boolean(false)
                }
            )
        }) else {
            return withdrawal(AvailabilitySource::FactsMissing);
        };
        let detector = record.source_detector.as_str();
        let snapshot = record.source_snapshot_id.as_str();
        if !seed_available || detector == POLICY_INSTANCE_SEED_DETECTOR {
            return withdrawal(AvailabilitySource::Configured);
        }
        if detector == BACKEND_SELFCHECK_AVAILABILITY_DETECTOR
            && snapshot.starts_with(BACKEND_SELFCHECK_AVAILABILITY_SNAPSHOT_PREFIX)
        {
            return withdrawal(AvailabilitySource::SelfCheck);
        }
        if detector == DEVICE_LINK_AVAILABILITY_DETECTOR
            && let Some(state) = snapshot.strip_prefix(DEVICE_LINK_AVAILABILITY_SNAPSHOT_PREFIX)
        {
            return crate::policy_host::AvailabilityWithdrawal {
                device_link_state: DeviceLinkState::ALL
                    .iter()
                    .copied()
                    .find(|known| known.as_str() == state),
                ..withdrawal(AvailabilitySource::DeviceLink)
            };
        }
        if detector == DEVICE_STATE_AVAILABILITY_DETECTOR
            && let Some(hold) = snapshot.strip_prefix(DEVICE_STATE_AVAILABILITY_SNAPSHOT_PREFIX)
        {
            return crate::policy_host::AvailabilityWithdrawal {
                device_hold: DeviceHold::ALL
                    .iter()
                    .copied()
                    .find(|known| known.as_str() == hold),
                ..withdrawal(AvailabilitySource::DeviceState)
            };
        }
        // Workflow #479 F-2: a handset whose device system has no backend in this build.
        if detector == DEVICE_SYSTEM_AVAILABILITY_DETECTOR
            && snapshot.starts_with(DEVICE_SYSTEM_AVAILABILITY_SNAPSHOT_PREFIX)
        {
            return withdrawal(AvailabilitySource::DeviceSystem);
        }
        // Since 0.12.200: an instance whose emulator the start's discovery did not resolve, with
        // the code its snapshot names when the catalog lists it.
        if detector == EMULATOR_DISCOVERY_AVAILABILITY_DETECTOR
            && let Some(refusal) =
                snapshot.strip_prefix(EMULATOR_DISCOVERY_AVAILABILITY_SNAPSHOT_PREFIX)
        {
            return crate::policy_host::AvailabilityWithdrawal {
                failure_code: Outcome::relayed(refusal)
                    .code()
                    .registered()
                    .filter(|code| code.as_str() == refusal),
                ..withdrawal(AvailabilitySource::EmulatorUnresolved)
            };
        }
        withdrawal(AvailabilitySource::OtherPublisher)
    }

    /// Workflow #317 sc2: republishes the configured seed of `session.instance.available`
    /// (`available`, with the seed's own detector, snapshot id and digest) as a new observation
    /// at the host clock, through [`Self::publish_fact`].
    pub(super) fn restore_policy_instance_availability(
        &self,
        instance_alias: &str,
        available: bool,
    ) -> RuntimeHostResult<()> {
        self.publish_policy_instance_availability(
            instance_alias,
            available,
            POLICY_INSTANCE_SEED_DETECTOR,
            |digest| format!("snapshot:policy-config:{digest}"),
        )
    }

    /// The one publisher of the Runtime's own `session.instance.available` records (the self-check
    /// gate's withdrawals and restores, and the device link's, device state's and device system's
    /// withdrawals), through [`Self::publish_facts`] as `publish_fact` publishes. #503 ISO-A (the
    /// coordinator's ruling 3): its observation is the host clock, or one millisecond after what
    /// the store holds for the key when the clock is not later, read and written in one hold of
    /// `fact_write_gate` (`FactPublicationPurpose::RuntimeAvailability`), so two writes in one
    /// millisecond, or a write after a wall-clock step back, are not refused
    /// `fact_observation_not_newer`. The store's rule and every fact a client publishes are as
    /// before.
    fn publish_policy_instance_availability(
        &self,
        instance_alias: &str,
        available: bool,
        source_detector: &str,
        source_snapshot_id: impl FnOnce(&str) -> String,
    ) -> RuntimeHostResult<()> {
        let value = ContractFactValue::Boolean(available);
        let digest =
            policy_instance_seed_digest(instance_alias, POLICY_INSTANCE_AVAILABLE_KEY, &value)?;
        self.publish_facts(
            actingcommand_contract::FactObservation {
                records: vec![FactRecord {
                    scope: FactScope::Instance {
                        instance_id: instance_alias.to_owned(),
                    },
                    key: POLICY_INSTANCE_AVAILABLE_KEY.to_owned(),
                    content: FactContent::Inline { value },
                    observed_at_unix_ms: self.clock.sample()?.unix_ms,
                    expires_at_unix_ms: None,
                    ttl_policy: None,
                    confidence_milli: 1_000,
                    source_detector: source_detector.to_owned(),
                    source_snapshot_id: source_snapshot_id(&digest),
                    schema_version: POLICY_INSTANCE_SEED_SCHEMA.to_owned(),
                    resource_bundle_hash: digest,
                    invalidate_on: Vec::new(),
                }],
            },
            None,
            FactPublicationPurpose::RuntimeAvailability,
        )
        .map(|_| ())
    }

    /// Workflow #392 DA-A (model 392 v1.1, sections 8.1 and 12.1): records the display of a
    /// task's first frame whose geometry passed as the four instance facts `display.frame_extent`,
    /// `display.rotation`, `display.orientation` and `display.aspect`. Nothing checks or refuses
    /// them. Only an instance bound to a device (physical provenance with a device endpoint, the
    /// instances whose connection is self-checked) has a display to record; any other instance
    /// records nothing. When the instance's active records already hold these four values,
    /// nothing is appended; otherwise the four records are one new observation at the host
    /// clock, through [`Self::publish_facts`] (source `runtime`, system links), whose snapshot
    /// id `display:<digest>` and `resource_bundle_hash` are the SHA-256 of the instance alias
    /// and the values. A refusal is returned to the caller.
    pub(super) fn publish_display_facts(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
        extent: CaptureExtent,
        geometry: &CaptureGeometryObservation,
    ) -> RuntimeHostResult<()> {
        let device_bound = lock(
            &self.registered_instances,
            HostLocation::ObserveTaskGeometry,
        )?
        .get(&instance_id)
        .is_some_and(RegisteredInstance::device_self_checked);
        if !device_bound {
            return Ok(());
        }
        let rotation = match geometry {
            CaptureGeometryObservation::Observed(geometry) => match geometry.rotation {
                CaptureRotationObservation::Observed { rotation, .. } => Some(rotation),
                CaptureRotationObservation::NotProvidedBySource => None,
            },
            CaptureGeometryObservation::Unknown(_)
            | CaptureGeometryObservation::NotApplicable(_) => None,
        };
        let display = DisplayFacts::new(extent, rotation);
        let values = display.values();
        let scope = FactScope::Instance {
            instance_id: instance_alias.to_owned(),
        };
        let recorded = {
            let _gate = lock(&self.fact_write_gate, HostLocation::ObserveTaskGeometry)?;
            let stored = lock(&self.facts, HostLocation::ObserveTaskGeometry)?;
            values.iter().all(|(key, value)| {
                stored.active_record(&scope, key).is_some_and(|record| {
                    matches!(&record.content, FactContent::Inline { value: active } if active == value)
                })
            })
        };
        if recorded {
            return Ok(());
        }
        let digest = display.digest(instance_alias);
        let observed_at_unix_ms = self.clock.sample()?.unix_ms;
        self.publish_facts(
            actingcommand_contract::FactObservation {
                records: values
                    .into_iter()
                    .map(|(key, value)| FactRecord {
                        scope: scope.clone(),
                        key: key.to_owned(),
                        content: FactContent::Inline { value },
                        observed_at_unix_ms,
                        expires_at_unix_ms: None,
                        ttl_policy: None,
                        confidence_milli: 1_000,
                        source_detector: DISPLAY_FACT_DETECTOR.to_owned(),
                        source_snapshot_id: format!("display:{digest}"),
                        schema_version: DISPLAY_FACT_SCHEMA.to_owned(),
                        resource_bundle_hash: digest.clone(),
                        invalidate_on: Vec::new(),
                    })
                    .collect(),
            },
            None,
            FactPublicationPurpose::Ordinary,
        )
        .map(|_| ())
    }

    pub(super) fn instance_fact_snapshot(
        &self,
        context: InstanceFactContext,
    ) -> RuntimeHostResult<InstanceFactSnapshot> {
        let _gate = lock(
            &self.fact_write_gate,
            HostLocation::ReadInstanceFactSnapshot,
        )?;
        self.synchronize_fact_store_under_gate()?;
        // #411 A51 (R3): a position the writer did not answer in time fails only this read.
        let ledger_position = self
            .ledger
            .latest_sequence()
            .map_err(|error| ledger_read_error(&error, HostLocation::ReadInstanceFactPosition))?;
        lock(&self.facts, HostLocation::ReadInstanceFactSnapshot)?
            .snapshot(context, ledger_position)
    }

    pub(super) fn append_event(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        payload: impl Into<actingcommand_contract::EventPayloadDraft>,
    ) -> Result<PersistedEvent, RequestFailure> {
        self.append_event_raw(severity, source, module, actor, links, payload)
            .map_err(RequestFailure::poison_without_terminal)
    }

    pub(super) fn append_event_observed(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        payload: impl Into<actingcommand_contract::EventPayloadDraft>,
    ) -> (
        Result<PersistedEvent, RequestFailure>,
        task_timing::AppendObservation,
    ) {
        let mut observation = task_timing::AppendObservation::default();
        let result = self
            .append_event_raw_with_observation(
                severity,
                source,
                module,
                actor,
                links,
                (payload, Some(&mut observation)),
            )
            .map_err(RequestFailure::poison_without_terminal);
        (result, observation)
    }

    pub(super) fn append_event_raw(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        payload: impl Into<actingcommand_contract::EventPayloadDraft>,
    ) -> RuntimeHostResult<PersistedEvent> {
        self.append_event_raw_with_observation(
            severity,
            source,
            module,
            actor,
            links,
            (payload, None),
        )
    }

    fn append_event_raw_with_observation(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        input: (
            impl Into<actingcommand_contract::EventPayloadDraft>,
            Option<&mut task_timing::AppendObservation>,
        ),
    ) -> RuntimeHostResult<PersistedEvent> {
        let (payload, mut observation) = input;
        let gate = self.fact_write_gate_observed(observation.as_deref_mut())?;
        let event = self.append_event_under_fact_gate_with_observation(
            severity,
            source,
            module,
            actor,
            links,
            (payload, observation.as_deref_mut()),
        )?;
        self.synchronize_after_append(gate, observation.as_deref_mut())?;
        self.observe_appended(&event, observation)?;
        Ok(event)
    }

    /// REC-CONTENT (the coordinator's ruling of 12-10, C1): the fact write gate one append holds
    /// from its draft to the fact store's synchronization after its write, its wait observed as the
    /// append's `fact_gate` stage.
    pub(super) fn fact_write_gate_observed(
        &self,
        mut observation: Option<&mut task_timing::AppendObservation>,
    ) -> RuntimeHostResult<MutexGuard<'_, ()>> {
        if let Some(value) = observation.as_mut() {
            value.fact_gate.begin();
        }
        let gate = lock(&self.fact_write_gate, HostLocation::AppendRuntimeEvent);
        if let Some(value) = observation.as_mut() {
            value.fact_gate.finish(gate.is_ok());
        }
        gate
    }

    /// REC-CONTENT (C1): after an append's write, under its gate `gate`: the fact store
    /// synchronized (observed as the append's `fact_sync` stage), then the gate let go. The
    /// invalidations the synchronization writes are drafted and checked there, after the record
    /// was written; a failure of any of it is the Runtime's.
    pub(super) fn synchronize_after_append(
        &self,
        gate: MutexGuard<'_, ()>,
        mut observation: Option<&mut task_timing::AppendObservation>,
    ) -> RuntimeHostResult<()> {
        if let Some(value) = observation.as_mut() {
            value.fact_sync.begin();
        }
        let synchronized = self.synchronize_fact_store_under_gate();
        if let Some(value) = observation.as_mut() {
            value.fact_sync.finish(synchronized.is_ok());
        }
        synchronized?;
        drop(gate);
        Ok(())
    }

    /// REC-CONTENT (C1): the pipeline's observation of the appended record `event`, once its gate
    /// is let go, observed as the append's `pipeline` stage.
    pub(super) fn observe_appended(
        &self,
        event: &PersistedEvent,
        mut observation: Option<&mut task_timing::AppendObservation>,
    ) -> RuntimeHostResult<()> {
        if let Some(value) = observation.as_mut() {
            value.pipeline.begin();
        }
        let pipeline = self.observe_pipeline_event(event);
        if let Some(value) = observation.as_mut() {
            value.pipeline.finish(pipeline.is_ok());
        }
        pipeline
    }

    pub(super) fn append_event_under_fact_gate(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        payload: impl Into<actingcommand_contract::EventPayloadDraft>,
    ) -> RuntimeHostResult<PersistedEvent> {
        self.append_event_under_fact_gate_with_observation(
            severity,
            source,
            module,
            actor,
            links,
            (payload, None),
        )
    }

    fn append_event_under_fact_gate_with_observation(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        input: (
            impl Into<actingcommand_contract::EventPayloadDraft>,
            Option<&mut task_timing::AppendObservation>,
        ),
    ) -> RuntimeHostResult<PersistedEvent> {
        let (payload, mut observation) = input;
        let draft = self.draft_under_fact_gate(
            severity,
            source,
            module,
            actor,
            links,
            (payload, observation.as_deref_mut()),
        )?;
        self.append_sanitized_under_fact_gate(draft, observation)
    }

    /// REC-CONTENT (the coordinator's ruling of 12-10, C1): one record's draft as the ledger takes
    /// it, under the fact write gate the caller holds: made (its identifier and its time) and
    /// sanitized by the ledger's content check, once, observed as the append's `draft` stage.
    /// Nothing is written: a draft the check refuses is a sanitization failure
    /// (`crate::events::is_sanitization_failure`), and the caller hands a passed one to
    /// [`Self::append_sanitized_under_fact_gate`].
    pub(super) fn draft_under_fact_gate(
        &self,
        severity: EventSeverity,
        source: EventSource,
        module: OriginModule,
        actor: EventActor,
        links: EventLinksDraft,
        input: (
            impl Into<actingcommand_contract::EventPayloadDraft>,
            Option<&mut task_timing::AppendObservation>,
        ),
    ) -> RuntimeHostResult<actingcommand_contract::SanitizedEventDraft> {
        let (payload, mut observation) = input;
        if let Some(value) = observation.as_mut() {
            value.draft.begin();
        }
        let draft = (|| {
            let draft =
                self.events
                    .draft(severity, source, module, actor, links.clone(), payload)?;
            self.events.sanitize(draft)
        })();
        if let Some(value) = observation.as_mut() {
            value.draft.finish(draft.is_ok());
        }
        draft
    }

    /// REC-CONTENT (C1): the write of `draft`, a record [`Self::draft_under_fact_gate`] made and
    /// the content check passed, under the fact write gate the caller holds; the draft is not
    /// checked again. Then, as for every record: its wake raised, the device diagnostics and the
    /// stability count of the written record (each failure of them latched), and the agent-wake
    /// tap. The fact store's synchronization is the caller's.
    pub(super) fn append_sanitized_under_fact_gate(
        &self,
        draft: actingcommand_contract::SanitizedEventDraft,
        mut observation: Option<&mut task_timing::AppendObservation>,
    ) -> RuntimeHostResult<PersistedEvent> {
        if let Some(value) = observation.as_mut() {
            value.writer_response.begin();
        }
        // REC-CONTENT (test 7), tests only: the ledger's write of the next record of the type a
        // test names fails, as a writer that gave up on it would; nothing is written.
        #[cfg(test)]
        if let Some(error) = self.injected_record_write_failure_for_test(draft.event_type())? {
            if let Some(value) = observation.as_mut() {
                value.writer_response.finish(false);
            }
            return Err(error);
        }
        let appended = if let Some(value) = observation.as_mut() {
            let (result, ledger_observation) = self.ledger.append_with_observation(draft);
            value.ledger = ledger_observation;
            result
        } else {
            self.ledger.append(draft)
        };
        if let Some(value) = observation.as_mut() {
            value.writer_response.finish(appended.is_ok());
        }
        // Workflow #383 AO-1: no latch refuses the later appends; a write the ledger gave up on
        // stops the Runtime by its dump (`contracts/ledger-observer.md` §9.2). #422 LN-WS (R4):
        // the failure keeps the ledger's code as its cause. Incident 12-27 (§9.5): a slow writer is
        // no failure: the append waited until the record was written, under this gate, and what
        // fails here is a writer that gave up, was found stalled or ended (`ledger_write_failed`,
        // `writer_unavailable`), or a record it refused.
        let event = appended
            .map_err(|error| ledger_error_caused_by(HostLocation::AppendRuntimeEvent, &error))?;
        // Workflow #383 AO-7: the record is committed; its wake, if any, reaches the driver
        // from here, not from the ledger.
        self.policy_wakes.raise(event.event_type());
        if let Some(value) = observation.as_mut() {
            value.device_diagnostics.begin();
        }
        let diagnostic = self.observe_device_diagnostics_under_fact_gate(&event);
        if let Some(value) = observation.as_mut() {
            value.device_diagnostics.finish(diagnostic.is_ok());
        }
        if let Err(error) = diagnostic {
            self.fatal.mark(error.clone())?;
            return Err(error);
        }
        // Workflow #387 D1c (M387 §3.4): direction ①'s count of the committed record, in memory
        // under its own leaf lock; nothing is recorded and no ladder is admitted on the write
        // path (the lease sweep admits what it registered).
        if let Err(error) = self.count_stability_record(&event) {
            self.fatal.mark(error.clone())?;
            return Err(error);
        }
        // Workflow #432 AGT-2: the agent-wake tap, the same pattern: a first trigger's committed
        // record is offered to the bounded queue under its own leaf lock, a full queue drops and
        // counts, and nothing is recorded or can fail on the write path.
        self.offer_wake_candidate(&event);
        Ok(event)
    }

    pub(super) fn synchronize_fact_store(&self) -> RuntimeHostResult<()> {
        let _gate = lock(&self.fact_write_gate, HostLocation::SynchronizeFactStore)?;
        self.synchronize_fact_store_under_gate()
    }

    pub(super) fn synchronize_fact_store_under_gate(&self) -> RuntimeHostResult<()> {
        let result: RuntimeHostResult<()> = (|| {
            let mut facts = lock(&self.facts, HostLocation::SynchronizeFactStore)?;
            facts.synchronize(&self.ledger)?;
            for invalidation in facts.pending_invalidations() {
                let work = facts.prepare_invalidation(&self.ledger, &invalidation)?;
                let links = self.events.system_links()?;
                let draft = self.events.draft(
                    EventSeverity::Info,
                    EventSource::Runtime,
                    OriginModule::FactStore,
                    EventActor::Runtime,
                    links.clone(),
                    FactPayloadDraft::invalidated(invalidation.data.clone(), AuditInput::new()),
                )?;
                let draft = self.events.sanitize(draft)?;
                let persisted = self
                    .ledger
                    .append_transaction(draft, Box::new(work))
                    .map_err(crate::fact_store::fact_transaction_error)?;
                // Workflow #383 AO-7: a committed invalidation changes the instance fact store.
                self.policy_wakes.raise(persisted.event_type());
                facts
                    .acknowledge_generated_invalidation(&invalidation.data, persisted.sequence())
                    .and_then(|()| self.observe_device_diagnostics_under_fact_gate(&persisted))
                    .inspect_err(|error| {
                        let _ = error
                            .diagnostics()
                            .recorded_event()
                            .set(*persisted.event_id());
                    })?;
            }
            Ok(())
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// REC-CONTENT (test 7), tests only: the failure a test armed for the ledger's write of the
    /// next record of `event_type` (`RuntimeHost::fail_next_record_write_for_test`), taken once:
    /// `run_record_write_injected_failure`, fatal, a `ledger_failure` as a writer's failure is.
    #[cfg(test)]
    fn injected_record_write_failure_for_test(
        &self,
        event_type: EventType,
    ) -> RuntimeHostResult<Option<RuntimeHostError>> {
        let mut armed = lock(
            &self.record_write_failure_for_test,
            crate::codes::test_spellings::TestLocation::InjectTestRunBreach,
        )?;
        if *armed != Some(event_type) {
            return Ok(None);
        }
        *armed = None;
        Ok(Some(RuntimeHostError::fatal(
            crate::codes::test_spellings::TestCode::RunRecordWriteInjectedFailure,
            crate::codes::test_spellings::TestLocation::InjectTestRunBreach,
            RuntimeErrorCode::LedgerFailure,
        )))
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// The console's live view, S5, test only: whether the fact write gate is held now, as an
    /// append holds it until the ledger's writer answered.
    pub(crate) fn fact_write_gate_held_for_test(&self) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(HostLocation::AppendRuntimeEvent)?;
        Ok(matches!(
            shared.fact_write_gate.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        ))
    }

    /// Workflow #428 S168-LB1a, test only: publishes `record` as a list reading's record is
    /// published at a run's end (the one purpose that writes under `inventory.list.`).
    pub(crate) fn publish_list_reading_for_test(
        &self,
        record: FactRecord,
    ) -> RuntimeHostResult<EventId> {
        self.work_ref(ContractLocation::PublishFact)?
            .publish_facts(
                actingcommand_contract::FactObservation {
                    records: vec![record],
                },
                None,
                FactPublicationPurpose::ListReading,
            )
            .map(|publication| publication.event_id)
    }

    /// Workflow #428 S168-LB1a, test only: the evaluation's facts as the authoritative projection
    /// gives them now, under the gates an evaluation reads them under.
    pub(crate) fn projected_policy_facts_for_test(
        &self,
    ) -> RuntimeHostResult<actingcommand_policy::EvaluationFacts> {
        self.projected_policy_inputs_for_test()
            .map(|(facts, ..)| facts)
    }

    /// #455 P2, test only: the evaluation's facts, its resources and the readings of the pools
    /// read from rows of a list, as the authoritative projection gives them now, under the gates
    /// an evaluation reads them under.
    pub(crate) fn projected_policy_inputs_for_test(
        &self,
    ) -> RuntimeHostResult<(
        actingcommand_policy::EvaluationFacts,
        actingcommand_policy::EvaluationResources,
        actingcommand_policy::GivenPoolReadings,
    )> {
        let shared = self.shared_ref(HostLocation::ProjectPolicyFacts)?;
        let _outcome_gate = lock(
            &shared.policy_outcome_gate,
            HostLocation::SnapshotPolicyOutcomeState,
        )?;
        let mut policy = lock(shared.policy()?, HostLocation::ReadPolicyOutcomeKeys)?;
        let outcome_keys = policy.outcome_key_snapshot()?;
        let _fact_gate = lock(&shared.fact_write_gate, HostLocation::ProjectPolicyFacts)?;
        shared.project_authoritative_policy_inputs_under_gate(
            &mut policy,
            HostLocation::ProjectPolicyFacts,
            &outcome_keys,
            None,
        )
    }
}
