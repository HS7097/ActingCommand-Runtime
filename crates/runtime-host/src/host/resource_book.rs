// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B1 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
//! `contracts/instance-fact-store.md`, "Resource book facts"): the host side of an instance's
//! resource book `session.book`, whose version 1 format is the contract crate's
//! (`actingcommand_contract::ResourceBook`).
//!
//! - **Write.** [`HostShared::write_resource_book`] reads the instance's record, lets its caller
//!   change rows and publishes the whole book in one `fact.published` (purpose `ResourceBook`,
//!   origin and actor `runtime`), all in one hold of the fact write gate. Its observation is
//!   max(the Runtime clock, the previous record's observation + 1), and the publication is judged
//!   at it, so a write is never refused as not newer. A stored record the format cannot read is
//!   taken as no book: the write replaces it whole and records one Warning
//!   `resource_book_record_unreadable`, and the host goes on.
//! - **Reserved key.** Only that write publishes the key: any other publication is refused before
//!   the gate (`publish_facts`, `resource_book_key_reserved`).
//! - **Projection.** The record is never an ordinary fact of an evaluation
//!   (`InstanceFactStore::overlay_policy_facts_with_disposition` leaves it out).
//! - **Load.** An ordinary tagged record of the store: the start loads it with every other record.
//!
//! This slice has no writer outside tests: nothing books yet, so no record is written in production
//! and every evaluation is the one before the book. The booking slice calls the write; until then
//! its only callers are the test entries below.

use super::facts::FactPublicationPurpose;
use super::*;
use crate::codes::{ResourceBookCode, ResourceBookLocation};
use actingcommand_contract::{
    RESOURCE_BOOK_DETECTOR, RESOURCE_BOOK_FACT_KEY, ResourceBook, ResourceBookDefect,
    ResourceBookWrite, resource_book_snapshot_id,
};

/// The record's `schema_version`; the book's own version is in its header row.
const RESOURCE_BOOK_RECORD_SCHEMA: &str = "fact.v1";

impl HostShared {
    /// Writes the instance `alias`'s resource book as `edit` changes it: in one hold of the fact
    /// write gate the store is synchronized, the active record read (none, or one the format
    /// cannot read: an empty book), `edit` applied, and the whole book published in one
    /// `fact.published` from `resource_book:<write>:<subject>`, observed at max(the Runtime clock,
    /// the previous record's observation + 1). A record it could not read is recorded after the
    /// write as one Warning `resource_book_record_unreadable` (when the publication was refused
    /// short of fatal too, before its refusal is returned). A refusal of the store is returned as
    /// it is; a fatal one latches the Runtime.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn write_resource_book(
        &self,
        alias: &str,
        write: ResourceBookWrite,
        subject: &str,
        edit: impl FnOnce(&mut ResourceBook),
    ) -> RuntimeHostResult<()> {
        let mut unreadable = None;
        let result = (|| -> RuntimeHostResult<()> {
            let scope = FactScope::Instance {
                instance_id: alias.to_owned(),
            };
            let _gate = lock(&self.fact_write_gate, ResourceBookLocation::Write)?;
            self.synchronize_fact_store_under_gate()?;
            let previous = lock(&self.facts, ResourceBookLocation::Write)?
                .active_revision(&scope, RESOURCE_BOOK_FACT_KEY)
                .map(|(record, _, _)| (record.content.clone(), record.observed_at_unix_ms));
            let mut book = match &previous {
                None => ResourceBook::default(),
                Some((content, _)) => {
                    ResourceBook::read_content(content, alias).unwrap_or_else(|defect| {
                        unreadable = Some(defect);
                        ResourceBook::default()
                    })
                }
            };
            edit(&mut book);
            let now_unix_ms = self.clock.sample()?.unix_ms;
            let observed_at_unix_ms = previous.map_or(now_unix_ms, |(_, observed_at_unix_ms)| {
                now_unix_ms.max(observed_at_unix_ms.saturating_add(1))
            });
            self.publish_facts_under_gate(
                actingcommand_contract::FactObservation {
                    records: vec![resource_book_record(
                        alias,
                        book.value(alias),
                        resource_book_snapshot_id(write, subject),
                        observed_at_unix_ms,
                    )?],
                },
                None,
                FactPublicationPurpose::ResourceBook,
                (EventSource::Runtime, EventActor::Runtime),
            )?;
            Ok(())
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        } else if let Some(defect) = unreadable {
            self.record_resource_book_unreadable(alias, &defect)?;
        }
        result
    }

    /// One Warning `runtime.failed` with system links carrying `resource_book_record_unreadable`
    /// for the instance `alias`'s record and why it cannot be read, handed to the daemon's log
    /// too; it names no amount.
    fn record_resource_book_unreadable(
        &self,
        alias: &str,
        defect: &ResourceBookDefect,
    ) -> RuntimeHostResult<()> {
        let mut outcome = Outcome::new(ResourceBookCode::RecordUnreadable)
            .operation(ResourceBookLocation::Write)
            .alias(alias)
            .resource_book_problem(defect.problem);
        if let Some(member) = &defect.member {
            outcome = outcome.member(member.as_str());
        }
        if let Some(fact_key) = &defect.fact_key {
            outcome = outcome.fact_key(fact_key.as_str());
        }
        if let Some(schema_version) = &defect.schema_version {
            outcome = outcome.schema_version(schema_version.as_str());
        }
        self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.events.system_links()?,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "resource_book",
                    HostLocation::CommitFact,
                    "runtime_host",
                    ResourceBookLocation::Write.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(())
    }
}

/// One record of the instance `alias`'s book holding `value`, from `source_snapshot_id`, observed
/// at `observed_at_unix_ms`: no expiry, no `invalidate_on`, full confidence.
fn resource_book_record(
    alias: &str,
    value: ContractFactValue,
    source_snapshot_id: String,
    observed_at_unix_ms: u64,
) -> RuntimeHostResult<FactRecord> {
    let digest = resource_book_digest(alias, observed_at_unix_ms, &value)?;
    Ok(FactRecord {
        scope: FactScope::Instance {
            instance_id: alias.to_owned(),
        },
        key: RESOURCE_BOOK_FACT_KEY.to_owned(),
        content: FactContent::Inline { value },
        observed_at_unix_ms,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: RESOURCE_BOOK_DETECTOR.to_owned(),
        source_snapshot_id,
        schema_version: RESOURCE_BOOK_RECORD_SCHEMA.to_owned(),
        resource_bundle_hash: digest,
        invalidate_on: Vec::new(),
    })
}

/// The lowercase hex SHA-256 of the instance alias, the observation time and the value: the
/// record's `resource_bundle_hash`.
fn resource_book_digest(
    alias: &str,
    observed_at_unix_ms: u64,
    value: &ContractFactValue,
) -> RuntimeHostResult<String> {
    let bytes = serde_json::to_vec(&(alias, observed_at_unix_ms, value)).map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::FactSnapshotEncodeFailed,
            ResourceBookLocation::Write,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// What the store holds of an instance's book: `None` without a record, else the book or why it
/// cannot be read.
#[cfg(test)]
pub(crate) type StoredResourceBook = Option<Result<ResourceBook, ResourceBookDefect>>;

#[cfg(test)]
impl RuntimeHost {
    /// Workflow #522 BOOK-B1, test only: the Runtime's write of the instance `alias`'s book, from
    /// the run `subject`, setting each of `rows` (a key and its row, each one the format holds).
    pub(crate) fn write_resource_book_rows_for_test(
        &self,
        alias: &str,
        subject: &str,
        rows: Vec<(String, actingcommand_contract::ResourceBookRow)>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(ResourceBookLocation::Write)?
            .write_resource_book(alias, ResourceBookWrite::Booked, subject, |book| {
                for (fact_key, row) in rows {
                    book.set_row(&fact_key, row)
                        .expect("a row the book's format holds");
                }
            })
    }

    /// Workflow #522 BOOK-B1, test only: the instance `alias`'s book as the store holds it now.
    pub(crate) fn resource_book_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<StoredResourceBook> {
        let active = self
            .shared_ref(ResourceBookLocation::Write)?
            .active_fact_revision(
                &FactScope::Instance {
                    instance_id: alias.to_owned(),
                },
                RESOURCE_BOOK_FACT_KEY,
            )?;
        Ok(active.map(|(record, _, _)| ResourceBook::read_content(&record.content, alias)))
    }

    /// Workflow #522 BOOK-B1, test only: publishes `value` as the instance `alias`'s book record as
    /// it stands, from `resource_book:booked:<subject>` at the Runtime clock, through the
    /// book's own publication purpose: a record another writer made (an older or a newer Runtime,
    /// a restored ledger), which the format may not read.
    pub(crate) fn publish_resource_book_value_for_test(
        &self,
        alias: &str,
        value: ContractFactValue,
        subject: &str,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(ResourceBookLocation::Write)?;
        let record = resource_book_record(
            alias,
            value,
            resource_book_snapshot_id(ResourceBookWrite::Booked, subject),
            shared.clock.sample()?.unix_ms,
        )?;
        shared
            .publish_facts(
                actingcommand_contract::FactObservation {
                    records: vec![record],
                },
                None,
                FactPublicationPurpose::ResourceBook,
            )
            .map(|_| ())
    }
}
