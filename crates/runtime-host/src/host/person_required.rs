// SPDX-License-Identifier: AGPL-3.0-only

//! #479 PERSON (beside UPD-1, `host/application_update.rs`): the host's writes and reads of the
//! instance fact `health.application.person_required` (`crate::person_required`), its only writer:
//!
//! - the page, before the terminal of any run (scheduled, direct, a startup package's, a ladder
//!   rung's) that a shared interrupt page with `result: person_required` ended
//!   (`standard_pack.rs`, `end_by_person_required`);
//! - the empty text, when a person's resume of the instance lets it go (`requests.rs`, the
//!   `ResumeScheduling` of one instance); nothing when the instance waits for no one.
//!
//! Nothing else writes it: no run's success, no time, no count, no start (it is not seeded) and no
//! client. A write of the value the active record already holds appends nothing, so a later run
//! that meets the same page keeps the wait's first time. A record is observed at max(now on the
//! Runtime clock, the previous record's observation + 1). No record expires or carries
//! `invalidate_on`.

use super::facts::FactPublicationPurpose;
use super::*;
use crate::codes::HostCode;
use crate::person_required::{
    PERSON_REQUIRED_DETECTOR, PERSON_REQUIRED_FACT_KEY, PERSON_REQUIRED_RESUME_PREFIX,
    PERSON_REQUIRED_RUN_PREFIX, PERSON_REQUIRED_SCHEMA, PersonWait,
};
use actingcommand_contract::codes::ContractLocation;

impl HostShared {
    /// Records the instance `alias`'s `health.application.person_required` as `page_id` (the
    /// empty text: no wait), from `source_snapshot_id`, unless its active record already holds that
    /// value. The record is observed at max(now on the Runtime clock, the previous record's
    /// observation + 1). A refusal of the store is returned as it is (the caller fails its run or
    /// its request, Fail Loud); a fatal one too.
    pub(super) fn record_person_required(
        &self,
        alias: &str,
        page_id: &str,
        source_snapshot_id: String,
    ) -> RuntimeHostResult<()> {
        let scope = FactScope::Instance {
            instance_id: alias.to_owned(),
        };
        let value = ContractFactValue::String(page_id.to_owned());
        let content = FactContent::Inline {
            value: value.clone(),
        };
        let active = self.active_fact_revision(&scope, PERSON_REQUIRED_FACT_KEY)?;
        if active
            .as_ref()
            .is_some_and(|(record, _, _)| record.content == content)
        {
            return Ok(());
        }
        let now_unix_ms = self.clock.sample()?.unix_ms;
        let observed_at_unix_ms = active.as_ref().map_or(now_unix_ms, |(record, _, _)| {
            now_unix_ms.max(record.observed_at_unix_ms.saturating_add(1))
        });
        let digest = person_required_digest(alias, observed_at_unix_ms, &value)?;
        self.publish_facts(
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
        )
        .map(|_| ())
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

    /// A person's resume of the instance `alias` (the request `request_id`) lets its wait go: the
    /// empty text from `person_required:resume:<request_id>`, when its fact names a page; nothing
    /// otherwise. The next run of the instance starts from its entry, as any run does. A refusal
    /// of the store fails the resume (Fail Loud) and leaves the instance waiting; a fatal one
    /// poisons it.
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
            )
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
