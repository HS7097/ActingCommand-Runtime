// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B1 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
//! `contracts/instance-fact-store.md`, "Resource book facts"): the host side of an instance's
//! resource book `session.book`, whose version 1 format is the contract crate's
//! (`actingcommand_contract::ResourceBook`).
//!
//! - **Write.** [`HostShared::edit_resource_book_under_gate`] reads the instance's record and the
//!   active real record of each key it is given or the book holds, lets its caller change rows and
//!   publishes the whole book in one `fact.published` (purpose `ResourceBook`, origin and actor
//!   `runtime`), all in one hold of the fact write gate. Its observation is max(the Runtime clock,
//!   the previous record's observation + 1), and the publication is judged at it, so a write is
//!   never refused as not newer. A stored record the format cannot read is taken as no book: the
//!   write replaces it whole and records one Warning `resource_book_record_unreadable`, and the
//!   host goes on.
//! - **Reserved key.** Only that write publishes the key: any other publication is refused before
//!   the gate (`publish_facts`, `resource_book_key_reserved`).
//! - **Projection.** The record is never an ordinary fact of an evaluation
//!   (`InstanceFactStore::overlay_policy_facts_with_disposition` leaves it out).
//! - **Load.** An ordinary tagged record of the store: the start loads it with every other record.
//!
//! Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"; the coordinator's rulings
//! of 12-20): the writers, each planned by `crate::resource_booking`:
//!
//! - **A run's end** ([`HostShared::book_run_under_gate`]): in the hold of the gate its terminal is
//!   committed in, before the terminal, by what the run's control noted as it went (its package's
//!   bookings, the confirmations they count, the adjustments that went into the book, the other
//!   keys it may change, whether it executed a step) and the outcome its terminal selects.
//! - **Outside a run** ([`HostShared::stop_resource_book`]): the start ends every row in force
//!   (`restart`); a client's pause of the instance (a takeover) and its own input on it end the
//!   rows in force and hold the others on their keys' changed records (`takeover`,
//!   `outside_input`).
//!
//! Nothing that goes wrong in a book's write changes a run's terminal or stops the host: a store's
//! refusal short of fatal is one Warning `resource_book_unwritten`, an underflow one Warning
//! `resource_book_underflow`; a fatal refusal latches the Runtime as every fact publication's does.
//! Only booked, never used: no reader of an evaluation reads the book in this slice. No record or
//! log line names an amount.

use super::facts::FactPublicationPurpose;
use super::*;
use crate::codes::{ResourceBookCode, ResourceBookLocation};
use crate::resource_booking::{BookBase, RunBooking, book_run, stop_book};
use actingcommand_contract::{
    RESOURCE_BOOK_DETECTOR, RESOURCE_BOOK_FACT_KEY, ResourceBook, ResourceBookDefect,
    ResourceBookEndReason, ResourceBookProblem, ResourceBookState, ResourceBookWrite,
    resource_book_snapshot_id,
};

/// The record's `schema_version`; the book's own version is in its header row.
const RESOURCE_BOOK_RECORD_SCHEMA: &str = "fact.v1";

/// What one edit of a book reads beside the book: each key's active real record, and whether the
/// stored record could not be read (no row opens then).
pub(super) struct BookRead {
    pub(super) bases: BTreeMap<String, BookBase>,
    pub(super) unreadable: bool,
}

/// What one edit wrote: its write's word and subject (`resource_book:<write>:<subject>`), and the
/// keys the host warns of beside it.
pub(super) struct BookEdit {
    pub(super) write: ResourceBookWrite,
    pub(super) subject: String,
    pub(super) underflows: Vec<(String, u32)>,
    pub(super) unwritten: Vec<String>,
}

/// What one edit met, recorded once the gate is released ([`HostShared::record_book_notes`]).
#[derive(Default)]
pub(super) struct BookNotes {
    alias: String,
    unreadable: Option<ResourceBookDefect>,
    /// The store's refusal of the write, short of fatal.
    refused: Option<RuntimeHostError>,
    underflows: Vec<(String, u32)>,
    unwritten: Vec<String>,
}

/// What a run's control notes for its end's book as the run goes (`ContainedRunControl`).
#[derive(Debug, Clone, Default)]
pub(super) struct RunBookNotes {
    /// The run's registered instance alias, the book's scope; empty until its package is noted.
    pub(super) alias: String,
    /// Its package's bookings, the confirmations they count, the adjustments that went into the
    /// book and the other keys it may change; the run's identity and outcome are the terminal's.
    pub(super) booking: RunBooking,
    /// The run recorded a step: it did not fail at its entry.
    pub(super) steps_began: bool,
}

/// The canonical text of a typed identifier (`evt_<hex>`, `run_<hex>`, `req_<hex>`).
pub(super) fn book_identifier_text(identifier: &impl serde::Serialize) -> Option<String> {
    serde_json::to_value(identifier)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
}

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
        let result = (|| -> RuntimeHostResult<BookNotes> {
            let _gate = lock(&self.fact_write_gate, ResourceBookLocation::Write)?;
            self.edit_resource_book_under_gate(
                alias,
                &BTreeSet::new(),
                None,
                |_| true,
                |book, _, _| {
                    edit(book);
                    Some(BookEdit {
                        write,
                        subject: subject.to_owned(),
                        underflows: Vec::new(),
                        unwritten: Vec::new(),
                    })
                },
            )
        })();
        match result {
            Err(error) => {
                if error.is_fatal() {
                    self.fatal.mark(error.clone())?;
                }
                Err(error)
            }
            Ok(notes) => {
                if let Some(defect) = &notes.unreadable {
                    self.record_resource_book_unreadable(alias, defect)?;
                }
                match notes.refused {
                    Some(error) => Err(error),
                    None => Ok(()),
                }
            }
        }
    }

    /// Workflow #522 BOOK-B2: the edit of the instance `alias`'s book under the fact write gate the
    /// caller holds: the store synchronized; the book's record read (an unreadable one is no
    /// book, noted); the active real record of each of `keys` and of each key the book holds
    /// read ([`BookBase`], `own` when its snapshot names the run `own_run`); when `may_change`
    /// answers that the edit can change the book read, the Runtime clock sampled once and `edit`
    /// applied at it; and, when it answers a write, the whole book published from its snapshot,
    /// observed at max(that instant, the previous record's observation + 1). An edit that cannot
    /// change anything samples no clock and writes nothing. What it met is answered for
    /// [`Self::record_book_notes`]: a refusal of the store short of fatal is noted, a fatal one
    /// returned (the caller latches it).
    pub(super) fn edit_resource_book_under_gate(
        &self,
        alias: &str,
        keys: &BTreeSet<String>,
        own_run: Option<&str>,
        may_change: impl FnOnce(&ResourceBook) -> bool,
        edit: impl FnOnce(&mut ResourceBook, &BookRead, u64) -> Option<BookEdit>,
    ) -> RuntimeHostResult<BookNotes> {
        let scope = FactScope::Instance {
            instance_id: alias.to_owned(),
        };
        self.synchronize_fact_store_under_gate()?;
        let mut notes = BookNotes {
            alias: alias.to_owned(),
            ..BookNotes::default()
        };
        let (previous, mut book) = {
            let facts = lock(&self.facts, ResourceBookLocation::Write)?;
            let previous = facts
                .active_revision(&scope, RESOURCE_BOOK_FACT_KEY)
                .map(|(record, _, _)| (record.content.clone(), record.observed_at_unix_ms));
            let book = match &previous {
                None => ResourceBook::default(),
                Some((content, _)) => {
                    ResourceBook::read_content(content, alias).unwrap_or_else(|defect| {
                        notes.unreadable = Some(defect);
                        ResourceBook::default()
                    })
                }
            };
            (previous, book)
        };
        let read = {
            let facts = lock(&self.facts, ResourceBookLocation::Write)?;
            let own_prefix = own_run.map(|run| format!("run:{run}/"));
            let bases = keys
                .iter()
                .cloned()
                .chain(book.rows().map(|(fact_key, _)| fact_key.to_owned()))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter_map(|fact_key| {
                    let (record, _, event_id) = facts.active_revision(&scope, &fact_key)?;
                    let base = BookBase {
                        event: book_identifier_text(&event_id)?,
                        value: match &record.content {
                            FactContent::Inline {
                                value: ContractFactValue::Integer(value),
                            } if *value >= 0 => Some(*value),
                            _ => None,
                        },
                        observed_at_unix_ms: record.observed_at_unix_ms,
                        own: own_prefix
                            .as_deref()
                            .is_some_and(|prefix| record.source_snapshot_id.starts_with(prefix)),
                    };
                    Some((fact_key, base))
                })
                .collect();
            BookRead {
                bases,
                unreadable: notes.unreadable.is_some(),
            }
        };
        if !may_change(&book) {
            return Ok(notes);
        }
        let now_unix_ms = self.clock.sample()?.unix_ms;
        let Some(edited) = edit(&mut book, &read, now_unix_ms) else {
            return Ok(notes);
        };
        notes.underflows = edited.underflows;
        notes.unwritten = edited.unwritten;
        let observed_at_unix_ms = previous.map_or(now_unix_ms, |(_, observed_at_unix_ms)| {
            now_unix_ms.max(observed_at_unix_ms.saturating_add(1))
        });
        let record = resource_book_record(
            alias,
            book.value(alias),
            resource_book_snapshot_id(edited.write, &edited.subject),
            observed_at_unix_ms,
        )?;
        match self.publish_facts_under_gate(
            actingcommand_contract::FactObservation {
                records: vec![record],
            },
            None,
            FactPublicationPurpose::ResourceBook,
            (EventSource::Runtime, EventActor::Runtime),
        ) {
            Ok(_) => {}
            Err(error) if error.is_fatal() => return Err(error),
            Err(error) => notes.refused = Some(error),
        }
        Ok(notes)
    }

    /// Workflow #522 BOOK-B2: what the run of the request `request_id` noted for its end's book,
    /// taken once from its control before its terminal takes the fact write gate; `None` for a
    /// terminal appended for no active run.
    pub(super) fn take_run_book_of(
        &self,
        request_id: RequestId,
    ) -> RuntimeHostResult<Option<RunBookNotes>> {
        let control = lock(&self.contained_runs, ResourceBookLocation::BookRun)?
            .get(&request_id)
            .cloned();
        Ok(control
            .map(|control| control.take_run_book())
            .transpose()?
            .flatten())
    }

    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): the book of a run by
    /// what its control noted (`notes`, [`Self::take_run_book_of`]), under the fact write gate the
    /// caller holds, in the hold its terminal is committed in and before it. `run_id` is the run's,
    /// `succeeded_on` the outcome key its terminal selects when it succeeded. A run with no notes,
    /// or no key to book or stop, writes nothing. What the write met is answered for
    /// [`Self::record_book_notes`].
    pub(super) fn book_run_under_gate(
        &self,
        notes: Option<RunBookNotes>,
        run_id: &impl serde::Serialize,
        succeeded_on: Option<&str>,
    ) -> RuntimeHostResult<Option<BookNotes>> {
        let Some(notes) = notes else {
            return Ok(None);
        };
        let Some(run) = book_identifier_text(run_id) else {
            return Ok(None);
        };
        let mut booking = notes.booking;
        booking.run = run;
        booking.outcome_key = succeeded_on.map(str::to_owned);
        booking.at_entry = !notes.steps_began;
        let keys = booking.keys();
        if notes.alias.is_empty() || keys.is_empty() {
            return Ok(None);
        }
        let start_unix_ms = self.instance_facts_loaded_at_unix_ms;
        // A run can change the book only when it books or diverts a key, or the book holds a row.
        let books_anything = !booking.bookings.is_empty() || !booking.diverted.is_empty();
        let edited = self.edit_resource_book_under_gate(
            &notes.alias,
            &keys,
            Some(&booking.run),
            |book| books_anything || !book.is_empty(),
            |book, read, now_unix_ms| {
                book_run(
                    book,
                    &booking,
                    &read.bases,
                    now_unix_ms,
                    start_unix_ms,
                    read.unreadable,
                )
                .map(|write| BookEdit {
                    write: write.write,
                    subject: booking.run.clone(),
                    underflows: write.underflows,
                    unwritten: write.unwritten,
                })
            },
        );
        // A failure short of fatal is the book's alone: it is noted and the terminal goes on.
        match edited {
            Ok(edited) => Ok(Some(edited)),
            Err(error) if error.is_fatal() => Err(error),
            Err(error) => Ok(Some(BookNotes {
                alias: notes.alias,
                refused: Some(error),
                ..BookNotes::default()
            })),
        }
    }

    /// Workflow #522 BOOK-B2 (ruling 10): the rows of the instance `alias`'s book in force, by key,
    /// each with the event of the record it rests on (its identifier's text) and what that record
    /// read; none without a book, or with one the format cannot read.
    pub(super) fn resource_book_rows_in_force(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<BTreeMap<String, (String, i64)>> {
        let scope = FactScope::Instance {
            instance_id: alias.to_owned(),
        };
        let Some((record, _, _)) = self.active_fact_revision(&scope, RESOURCE_BOOK_FACT_KEY)?
        else {
            return Ok(BTreeMap::new());
        };
        let Ok(book) = ResourceBook::read_content(&record.content, alias) else {
            return Ok(BTreeMap::new());
        };
        Ok(book
            .rows()
            .filter(|(_, row)| row.state == ResourceBookState::InForce)
            .map(|(fact_key, row)| {
                (
                    fact_key.to_owned(),
                    (row.base_event.clone(), row.base_value),
                )
            })
            .collect())
    }

    /// Workflow #522 BOOK-B2 (ruling 12): the keys of the instance `alias`'s pools the active
    /// catalog's task `task_id` consumes or produces (`crate::resource_booking::catalog_book_keys`);
    /// none without an active catalog.
    pub(super) fn catalog_book_keys(
        &self,
        task_id: &str,
        alias: &str,
    ) -> RuntimeHostResult<BTreeSet<String>> {
        let active = lock(self.policy()?, ResourceBookLocation::BookRun)?.active_loaded();
        Ok(active
            .map(|catalog| {
                crate::resource_booking::catalog_book_keys(catalog.compiled(), task_id, alias)
            })
            .unwrap_or_default())
    }

    /// Workflow #522 BOOK-B2: stops the instance `alias`'s book outside a run, in its own hold of
    /// the fact write gate: each row in force ends with `reason` (by `by`, a request's identifier's
    /// text); a takeover and a client's own input hold every other row on its key's changed record
    /// (`crate::resource_booking::stop_book`). The write's subject is `subject`, which names it
    /// alone. Nothing to stop writes nothing. A fatal refusal latches the Runtime and is returned;
    /// anything else is recorded and the caller goes on.
    pub(super) fn stop_resource_book(
        &self,
        alias: &str,
        reason: ResourceBookEndReason,
        by: Option<&str>,
        subject: &str,
    ) -> RuntimeHostResult<()> {
        let result = (|| -> RuntimeHostResult<BookNotes> {
            let _gate = lock(&self.fact_write_gate, ResourceBookLocation::Stop)?;
            let hold_others = reason != ResourceBookEndReason::Restart;
            self.edit_resource_book_under_gate(
                alias,
                &BTreeSet::new(),
                None,
                |book| !book.is_empty(),
                |book, read, now_unix_ms| {
                    stop_book(book, reason, by, hold_others, &read.bases, now_unix_ms).then(|| {
                        BookEdit {
                            write: ResourceBookWrite::Stopped(reason),
                            subject: subject.to_owned(),
                            underflows: Vec::new(),
                            unwritten: Vec::new(),
                        }
                    })
                },
            )
        })();
        match result {
            Err(error) => {
                if error.is_fatal() {
                    self.fatal.mark(error.clone())?;
                }
                Err(error)
            }
            Ok(notes) => self.record_book_notes(notes),
        }
    }

    /// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 11): the start ends every
    /// row in force of each registered instance's book (`restart`): what a run cut off by the stop
    /// did is not known, so each booked key is read once. The write's subject names this start
    /// (the instant it loaded the instance facts). A refusal short of fatal is recorded and the
    /// start goes on.
    pub(super) fn end_resource_books_on_start(&self) -> RuntimeHostResult<()> {
        let aliases = lock(&self.registered_instances, ResourceBookLocation::Stop)?
            .values()
            .map(|instance| instance.instance_alias.clone())
            .collect::<BTreeSet<_>>();
        let subject = format!("start-{}", self.instance_facts_loaded_at_unix_ms);
        for alias in aliases {
            match self.stop_resource_book(&alias, ResourceBookEndReason::Restart, None, &subject) {
                Ok(()) => {}
                Err(error) if error.is_fatal() => return Err(error),
                Err(_) => {}
            }
        }
        Ok(())
    }

    /// Workflow #522 BOOK-B2: a client's own act on the instance `instance_id` outside a run (an
    /// input, `outside_input`; a pause of it, `takeover`) stops its book, from the request
    /// `request_id` (the write's subject and its rows' `end_by`). An instance the host does not
    /// hold, or an identifier with no text, stops nothing.
    pub(super) fn stop_resource_book_of_instance(
        &self,
        instance_id: InstanceId,
        reason: ResourceBookEndReason,
        request_id: RequestId,
    ) -> RuntimeHostResult<()> {
        let alias = lock(&self.registered_instances, ResourceBookLocation::Stop)?
            .get(&instance_id)
            .map(|instance| instance.instance_alias.clone());
        let (Some(alias), Some(request)) = (alias, book_identifier_text(&request_id)) else {
            return Ok(());
        };
        self.stop_resource_book(&alias, reason, Some(&request), &request)
    }

    /// Workflow #522 BOOK-B2: [`Self::stop_resource_book_of_instance`] for an instance named by its
    /// alias.
    pub(super) fn stop_resource_book_of_alias(
        &self,
        alias: &str,
        reason: ResourceBookEndReason,
        request_id: RequestId,
    ) -> RuntimeHostResult<()> {
        let Some(request) = book_identifier_text(&request_id) else {
            return Ok(());
        };
        self.stop_resource_book(alias, reason, Some(&request), &request)
    }

    /// Workflow #522 BOOK-B2: what one edit of a book met, recorded once its gate is released: the
    /// unreadable record it replaced (`resource_book_record_unreadable`), each key whose row ended
    /// `underflow` (`resource_book_underflow`), and a write the store refused short of fatal or a
    /// row the format could not take (`resource_book_unwritten`). Each is one Warning
    /// `runtime.failed` with system links and the same line in the daemon's log; none names an
    /// amount.
    pub(super) fn record_book_notes(&self, notes: BookNotes) -> RuntimeHostResult<()> {
        if let Some(defect) = &notes.unreadable {
            self.record_resource_book_unreadable(&notes.alias, defect)?;
        }
        for (fact_key, runs) in &notes.underflows {
            self.record_resource_book_warning(
                Outcome::new(ResourceBookCode::Underflow)
                    .operation(ResourceBookLocation::BookRun)
                    .alias(notes.alias.as_str())
                    .fact_key(fact_key.as_str())
                    .booked_runs(*runs),
                ResourceBookLocation::BookRun,
            )?;
        }
        for fact_key in &notes.unwritten {
            self.record_resource_book_warning(
                Outcome::new(ResourceBookCode::Unwritten)
                    .operation(ResourceBookLocation::BookRun)
                    .alias(notes.alias.as_str())
                    .fact_key(fact_key.as_str())
                    .resource_book_problem(ResourceBookProblem::KeysExceeded),
                ResourceBookLocation::BookRun,
            )?;
        }
        if let Some(refusal) = &notes.refused {
            self.record_resource_book_warning(
                Outcome::new(ResourceBookCode::Unwritten)
                    .operation(ResourceBookLocation::Write)
                    .alias(notes.alias.as_str())
                    .caused_by(refusal.outcome()),
                ResourceBookLocation::Write,
            )?;
        }
        Ok(())
    }

    /// One Warning `runtime.failed` with system links carrying `outcome`, a book's warning at
    /// `location`, handed to the daemon's log too.
    fn record_resource_book_warning(
        &self,
        outcome: Outcome,
        location: ResourceBookLocation,
    ) -> RuntimeHostResult<()> {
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
                    location.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(())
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
        self.record_resource_book_warning(outcome, ResourceBookLocation::Write)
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

    /// Workflow #522 BOOK-B2, test only: the instance `alias`'s book stopped outside a run, from
    /// `subject`, as a start, a takeover or a client's input stops it.
    pub(crate) fn stop_resource_book_for_test(
        &self,
        alias: &str,
        reason: ResourceBookEndReason,
        subject: &str,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(ResourceBookLocation::Stop)?
            .stop_resource_book(alias, reason, Some(subject), subject)
    }
}
