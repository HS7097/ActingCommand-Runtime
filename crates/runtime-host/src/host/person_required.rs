// SPDX-License-Identifier: AGPL-3.0-only

//! #479 PERSON (beside UPD-1, `host/application_update.rs`): the host's writes and reads of the
//! instance fact `health.application.person_required` (`crate::person_required`), its only writer:
//!
//! - the page, before the terminal of any run (scheduled, direct, a startup package's, a ladder
//!   rung's) that a shared interrupt page with `result: person_required` ended
//!   (`standard_pack.rs`, `end_by_person_required`);
//! - the empty text, when a person's resume of the instance says the page is dealt with
//!   (fix round 1: `ResumeScheduling.person_dealt_with`, `policy_dispatch.rs`,
//!   `resume_scheduling`); a resume without that word ends no wait.
//!
//! Nothing else writes it: no run's success, no time, no count, no start (it is not seeded) and no
//! client. A write of the value the active record already holds appends nothing, so a later run
//! that meets the same page keeps the wait's first time. A record is observed at max(now on the
//! Runtime clock, the previous record's observation + 1). No record expires or carries
//! `invalidate_on`. Fix round 1: the active record is read, the observation taken and the new
//! record written in one hold of the fact write gate.
//!
//! Fix round 1 (`contracts/scheduling-blackout.md`, "Order of the deferrals", the person's wait):
//! the host keeps the waiting instances beside the fact (`person_waits`, a leaf lock its only
//! writer updates under the fact write gate and the start loads), so the gates that treat a wait
//! as a pause of the instance and of every other member of its device read it without the fact
//! write gate, which some of them are reached under: the routine gate (`lease.rs`), the ladder's
//! admission and holding checks (`recovery_ladder.rs`), the holds of the lease sweep's take-ups
//! (`unavailable_probe.rs`, `probe_hold`) and the automatic emulator start
//! (`emulator_autostart.rs`, `automatic_start_hold`).

use super::facts::FactPublicationPurpose;
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::person_required::{
    PERSON_REQUIRED_DETECTOR, PERSON_REQUIRED_FACT_KEY, PERSON_REQUIRED_RESUME_PREFIX,
    PERSON_REQUIRED_RUN_PREFIX, PERSON_REQUIRED_SCHEMA, PersonWait,
};
use actingcommand_contract::codes::ContractLocation;

impl HostShared {
    /// Records the instance `alias`'s `health.application.person_required` as `page_id` (the
    /// empty text: no wait), from `source_snapshot_id`, unless its active record already holds that
    /// value. The record is observed at max(now on the Runtime clock, the previous record's
    /// observation + 1). Fix round 1: the active record is read, the time taken and the record
    /// written in one hold of the fact write gate, so no other write of the key comes between, and
    /// the waiting instances the host keeps (`person_waits`) follow the record under the same hold.
    /// A refusal of the store is returned as it is (the caller fails its run or its request, Fail
    /// Loud); a fatal one too, and it latches the Runtime.
    pub(super) fn record_person_required(
        &self,
        alias: &str,
        page_id: &str,
        source_snapshot_id: String,
    ) -> RuntimeHostResult<()> {
        let instance_id = self
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let result = (|| -> RuntimeHostResult<()> {
            let scope = FactScope::Instance {
                instance_id: alias.to_owned(),
            };
            let value = ContractFactValue::String(page_id.to_owned());
            let content = FactContent::Inline {
                value: value.clone(),
            };
            let _gate = lock(&self.fact_write_gate, ContractLocation::PublishFact)?;
            self.synchronize_fact_store_under_gate()?;
            let previous = lock(&self.facts, ContractLocation::PublishFact)?
                .active_revision(&scope, PERSON_REQUIRED_FACT_KEY)
                .map(|(record, _, _)| (record.content.clone(), record.observed_at_unix_ms));
            if previous.as_ref().is_some_and(|(held, _)| *held == content) {
                return Ok(());
            }
            let now_unix_ms = self.clock.sample()?.unix_ms;
            let observed_at_unix_ms = previous.map_or(now_unix_ms, |(_, observed_at_unix_ms)| {
                now_unix_ms.max(observed_at_unix_ms.saturating_add(1))
            });
            let digest = person_required_digest(alias, observed_at_unix_ms, &value)?;
            self.publish_facts_under_gate(
                actingcommand_contract::FactObservation {
                    records: vec![FactRecord {
                        scope,
                        key: PERSON_REQUIRED_FACT_KEY.to_owned(),
                        content,
                        observed_at_unix_ms,
                        expires_at_unix_ms: None,
                        ttl_policy: None,
                        confidence_milli: 1_000,
                        source_detector: PERSON_REQUIRED_DETECTOR.to_owned(),
                        source_snapshot_id,
                        schema_version: PERSON_REQUIRED_SCHEMA.to_owned(),
                        resource_bundle_hash: digest,
                        invalidate_on: Vec::new(),
                    }],
                },
                None,
                FactPublicationPurpose::PersonRequired,
                (EventSource::Runtime, EventActor::Runtime),
            )?;
            let mut waits = lock(&self.person_waits, HostLocation::ReadPersonWaits)?;
            if page_id.is_empty() {
                waits.remove(&instance_id);
            } else {
                waits.insert(instance_id, observed_at_unix_ms);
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

    /// The instance `alias`'s wait for a person as the store holds it now: the page and since when,
    /// `None` when its fact names no page or it has none.
    pub(super) fn person_required_wait(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<PersonWait>> {
        let active = self.active_fact_revision(
            &FactScope::Instance {
                instance_id: alias.to_owned(),
            },
            PERSON_REQUIRED_FACT_KEY,
        )?;
        Ok(active.and_then(|(record, _, _)| match &record.content {
            FactContent::Inline {
                value: ContractFactValue::String(page_id),
            } if !page_id.is_empty() => Some(PersonWait {
                page_id: page_id.clone(),
                since_unix_ms: record.observed_at_unix_ms,
            }),
            _ => None,
        }))
    }

    /// Fix round 1: the waiting instances the host keeps (`person_waits`), loaded from the store at
    /// the start, before any gate reads them: each registered instance whose fact names a page,
    /// with since when.
    pub(super) fn load_person_waits(&self) -> RuntimeHostResult<()> {
        let instances = lock(&self.registered_instances, HostLocation::ReadPersonWaits)?
            .values()
            .map(|instance| (instance.instance_id(), instance.instance_alias.clone()))
            .collect::<Vec<_>>();
        let mut loaded = BTreeMap::new();
        for (instance_id, alias) in instances {
            if let Some(wait) = self.person_required_wait(&alias)? {
                loaded.insert(instance_id, wait.since_unix_ms);
            }
        }
        *lock(&self.person_waits, HostLocation::ReadPersonWaits)? = loaded;
        Ok(())
    }

    /// Workflow #513 B1-1b: [`Self::load_person_waits`]'s step for one registered instance, which
    /// an instance added while the Runtime runs takes too: its wait, when its fact names a page.
    pub(super) fn load_person_wait_of(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        if let Some(wait) = self.person_required_wait(alias)? {
            lock(&self.person_waits, HostLocation::ReadPersonWaits)?
                .insert(instance_id, wait.since_unix_ms);
        }
        Ok(())
    }

    /// Fix round 1 (`contracts/scheduling-blackout.md`, "Order of the deferrals", the person's
    /// wait): when a person's wait holds `instance_id` as a pause of it would: the observation of
    /// the wait of the first member of its device, itself included, that waits for a person (a
    /// device group of several waits whole for any one of its members); `None` when none waits.
    /// Read from the waiting instances the host keeps, a leaf lock, so any gate may ask it.
    pub(super) fn person_wait_holding(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<u64>> {
        let members = self.device_members(instance_id);
        let waits = lock(&self.person_waits, HostLocation::ReadPersonWaits)?;
        Ok(members.iter().find_map(|member| waits.get(member).copied()))
    }

    /// Workflow #526 rest here, fix round 3: the member whose wait [`Self::person_wait_holding`]
    /// answers for `instance_id`; `None` when none waits.
    pub(super) fn person_waiting_member(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<InstanceId>> {
        let members = self.device_members(instance_id);
        let waits = lock(&self.person_waits, HostLocation::ReadPersonWaits)?;
        Ok(members
            .into_iter()
            .find(|member| waits.contains_key(member)))
    }

    /// Fix round 1: whether a person's wait holds `instance_id` ([`Self::person_wait_holding`]).
    pub(super) fn person_wait_holds(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(self.person_wait_holding(instance_id)?.is_some())
    }

    /// Fix round 1: [`Self::person_wait_holding`] for the instance the registry names `alias`;
    /// `None` for an alias it does not name.
    pub(super) fn person_wait_holding_alias(&self, alias: &str) -> RuntimeHostResult<Option<u64>> {
        let instance_id = lock(&self.registered_instances, HostLocation::ReadPersonWaits)?
            .values()
            .find(|instance| instance.instance_alias == alias)
            .map(RegisteredInstance::instance_id);
        match instance_id {
            Some(instance_id) => self.person_wait_holding(instance_id),
            None => Ok(None),
        }
    }

    /// A person's resume of the instance `alias` (the request `request_id`) that says the page is
    /// dealt with lets its wait go: the empty text from `person_required:resume:<request_id>`, when
    /// its fact names a page; nothing otherwise. Fix round 1 (the coordinator's item 2): the wait
    /// ends the instance's stretch of entry blocks with it (`end_entry_stretch_at_person_release`),
    /// so a later failure at its entry climbs and tells a person again as in a new stretch. The
    /// next run of the instance starts from its entry, as any run does. A refusal of the store
    /// fails the resume (Fail Loud) and leaves the instance waiting; a fatal one poisons it.
    pub(super) fn release_person_required(
        &self,
        alias: &str,
        request_id: &RequestId,
    ) -> Result<(), RequestFailure> {
        let released = (|| -> RuntimeHostResult<()> {
            if self.person_required_wait(alias)?.is_none() {
                return Ok(());
            }
            self.record_person_required(
                alias,
                "",
                format!(
                    "{PERSON_REQUIRED_RESUME_PREFIX}{}",
                    crate::failure_identity::identifier_text(request_id)
                ),
            )?;
            let instance_id = self
                .resolve_instance(alias)
                .map_err(|failure| *failure.error)?
                .instance_id();
            self.end_entry_stretch_at_person_release(instance_id)
        })();
        match released {
            Ok(()) => Ok(()),
            Err(error) if error.is_fatal() => Err(RequestFailure::poison_without_terminal(error)),
            Err(error) => Err(RequestFailure::request(
                error,
                RuntimeReceiptState::Failed,
                None,
            )),
        }
    }
}

/// The `source_snapshot_id` of a run's write: `person_required:run:<run_id>`.
pub(super) fn person_required_run_snapshot(run_id: &RunId) -> String {
    format!(
        "{PERSON_REQUIRED_RUN_PREFIX}{}",
        crate::failure_identity::identifier_text(run_id)
    )
}

/// The lowercase hex SHA-256 of the instance alias, the observation time and the value: the
/// record's `resource_bundle_hash`.
fn person_required_digest(
    alias: &str,
    observed_at_unix_ms: u64,
    value: &ContractFactValue,
) -> RuntimeHostResult<String> {
    let bytes = serde_json::to_vec(&(alias, observed_at_unix_ms, value)).map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::FactSnapshotEncodeFailed,
            ContractLocation::PublishFacts,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}
