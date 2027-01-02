// SPDX-License-Identifier: AGPL-3.0-only

//! Private durable-store boundary. See contracts/ledger-store.md for the S0 contract.

use super::capture::Captured;
use super::flush::FlushReport;
use super::read_work::ReadWork;
use super::storage::{DurableStorage, EventStore, ReplayedPage};
use super::{CommitStatistics, GlobalLedgerResult, LedgerProjectViewObservation};
use crate::PersistedEvent;
use actingcommand_contract::outcome::Location;
use actingcommand_contract::{
    EventId, EventQuery, IdentifierIssuer, PolicyExecutionEventData, ProjectionProfile,
    RuntimeEventQueryPage, RuntimeEventQueryPageRequest,
};
use std::sync::Arc;

/// One opened, recovered store moves to the existing GlobalLedger writer.
/// Opening (including artifact verification) finishes before this transfer.
/// Reads address committed facts. SQLite view and artifact-reference reads authenticate
/// their physical snapshot through the existing database owner before returning.
/// Projection, subscriptions and public request validation belong to GlobalLedger.
pub(super) trait LedgerStore: Send + 'static {
    fn reconcile_prior_epoch_closes(
        &mut self,
        writer: actingcommand_contract::OwnerEpoch,
        journal: &crate::owner_journal::RuntimeOwnerJournal,
        after: Option<actingcommand_contract::PriorEpochScope>,
        deadline: std::time::Instant,
    ) -> GlobalLedgerResult<(
        Option<actingcommand_contract::PriorEpochScope>,
        Vec<PersistedEvent>,
    )>;
    fn release_lab_pin(
        &mut self,
        target: actingcommand_contract::LabPinReleaseTarget,
        request: actingcommand_contract::TerminalEvent,
    ) -> GlobalLedgerResult<(
        actingcommand_contract::LabPinReleaseResult,
        Vec<PersistedEvent>,
    )>;
    fn resolve_artifact(
        &self,
        selection: &super::LedgerArtifactSelection,
        deadline: std::time::Instant,
    ) -> GlobalLedgerResult<super::ResolvedLedgerArtifact>;
    fn retention_candidates(
        &self,
        after: Option<actingcommand_contract::ArtifactId>,
    ) -> GlobalLedgerResult<super::ArtifactRetentionCandidates>;
    /// #422 LN-7c Q (final-query §2): at a frame cleaner pass start, the writer keeps of the
    /// capture frame objects only those in `live` (the live frame store) and the proof set.
    /// #422 QR-1: one bounded chunk of that trim, after `cursor` (from the first object when
    /// `None`), looking at no more than `max_objects` objects.
    fn retain_live_objects_chunk(
        &mut self,
        live: &std::collections::BTreeSet<actingcommand_contract::ArtifactId>,
        cursor: Option<super::LiveFramesCursor>,
        max_objects: usize,
    ) -> super::LiveFramesChunk;
    /// #422 QR-1: the committed point the reader pool reads at: the head, its record hash, the
    /// medium's marker and the eviction proofs, reusing `previous`'s proofs while they did not
    /// change. `None` for a store the reader pool cannot read (no SQLite medium).
    fn read_point(
        &self,
        _previous: Option<&super::reader_pool::ReadPoint>,
    ) -> Option<super::reader_pool::ReadPoint> {
        None
    }
    /// #422 QR-1, tests: `count` new capture frame objects, as if records had named them.
    #[cfg(test)]
    fn seed_frame_objects_for_test(
        &mut self,
        count: usize,
    ) -> Vec<actingcommand_contract::ArtifactId>;
    fn admit_artifact_eviction(
        &mut self,
        guard: actingcommand_artifact_store::ArtifactDeleteGuard,
    ) -> GlobalLedgerResult<(super::ArtifactEvictionAdmission, Vec<PersistedEvent>)>;
    fn finish_artifact_eviction(
        &mut self,
        permit: super::ArtifactEvictionPermit,
        disposition: actingcommand_contract::ArtifactEvictionDisposition,
        outcome: Option<actingcommand_contract::outcome::Outcome>,
    ) -> GlobalLedgerResult<PersistedEvent>;
    fn commit_statistics(&self) -> Arc<CommitStatistics>;

    /// Workflow #383 AO-2 (`contracts/ledger-observer.md` §8): commits one batch the flush
    /// thread took from the capture queue, in capture order. A committed record means durable
    /// persistence, index visibility and commit accounting; an error does not prove that no
    /// bytes or facts were committed.
    fn commit_captured(
        &mut self,
        batch: Vec<Captured>,
        identifiers: &IdentifierIssuer,
    ) -> FlushReport;
    /// Workflow #383 AO-2 (§8.4): the ledger sequence of a committed record, for the barrier.
    /// LN-5: read from the store's unique index; a failed read is that failure.
    fn committed_sequence(&self, event_id: &EventId) -> GlobalLedgerResult<Option<u64>>;

    /// Revalidates persisted admission/effect/release facts. Returns the existing
    /// or new completion, plus only newly appended events in sequence order. Incident 12-27: the
    /// decision's records are read from its dispatch intent's sequence on, when it is given.
    fn reconcile_scheduled_policy_settlement(
        &mut self,
        execution: PolicyExecutionEventData,
        intent_sequence: Option<u64>,
    ) -> GlobalLedgerResult<(PersistedEvent, Vec<PersistedEvent>)>;

    /// #411 A51 (R2): every read below stops where `work`'s budget runs out; a page answers
    /// incomplete, any other read `ledger_read_budget_exceeded` of `operation`. LN-5 (#422): each
    /// reads the store, one page of `history_page_rows` rows at a time.
    fn query_within(
        &self,
        query: &EventQuery,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>>;
    /// The page after `range.0` through `range.1`.
    fn query_page(
        &self,
        query: &EventQuery,
        range: (u64, u64),
        page_events: usize,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>>;
    fn latest_sequence(&self) -> u64;
    /// Workflow #422 LN-4 (`contracts/ledger-observer.md` §11.5 step 1): the index rows of `role`
    /// with a key starting with one of `prefixes`, and the head they are listed at.
    fn index_list(
        &self,
        role: super::LedgerIndexRole,
        prefixes: &[String],
    ) -> GlobalLedgerResult<super::index_read::LedgerIndexList>;
    /// Workflow #422 LN-4 (§11.5 steps 2 and 3): the checked records `rows` of `role` name.
    fn index_records(
        &self,
        role: super::LedgerIndexRole,
        rows: Vec<super::index_read::StoredIndexRow>,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Vec<super::LedgerIndexRecord>>;
    /// Workflow #422 LN-2 (`contracts/ledger-observer.md` §11.5): the tagged keys under
    /// `prefixes` with their checked latest records.
    fn tagged_state(
        &self,
        prefixes: &[String],
        work: &ReadWork,
    ) -> GlobalLedgerResult<super::LedgerTaggedState>;
    /// #422 LN-7c C: whether the capture frame or the run `target` names is in the store; `None`
    /// when `work`'s budget stopped the read first.
    fn evidence_target_known(
        &self,
        target: &super::LedgerEvidenceTarget,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Option<bool>>;
    /// #419 LN-WS-F (R2): the committed records through `through` that carry one of `artifacts`
    /// (the `artifact_id` index), in ledger order, within `work`'s budget;
    /// `ledger_read_budget_exceeded` of `operation` when it ran out.
    fn artifact_records(
        &self,
        artifacts: &std::collections::BTreeSet<actingcommand_contract::ArtifactId>,
        through: u64,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>>;
    /// Workflow #485 START-1: the runs with a link row in one span of `history_scan_rows`
    /// sequences after `after` (through `through` at most), each with the sequence of its first row
    /// in the span, in that order, and the sequence the span ends at (`after` when nothing is left
    /// to read).
    fn run_starts(
        &self,
        after: u64,
        through: u64,
    ) -> GlobalLedgerResult<(Vec<super::LedgerRunStart>, u64)>;
    fn project_view_page(
        &self,
        query: &EventQuery,
        profile: ProjectionProfile,
        request: &RuntimeEventQueryPageRequest,
        observation: &mut Option<LedgerProjectViewObservation>,
        work: &ReadWork,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage>;
    /// The replay page after `range.0` through `range.1`, and how far it goes.
    fn replay_page(
        &self,
        range: (u64, u64),
        page_events: usize,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<ReplayedPage>;
    /// #411 A51: the root a test hook names this store by (its canonical state root).
    #[cfg(any(test, feature = "test-hooks"))]
    fn hook_root(&self) -> std::path::PathBuf;
    fn close(self) -> GlobalLedgerResult<()>;
}

impl<B: DurableStorage> LedgerStore for EventStore<B> {
    fn reconcile_prior_epoch_closes(
        &mut self,
        writer: actingcommand_contract::OwnerEpoch,
        journal: &crate::owner_journal::RuntimeOwnerJournal,
        after: Option<actingcommand_contract::PriorEpochScope>,
        deadline: std::time::Instant,
    ) -> GlobalLedgerResult<(
        Option<actingcommand_contract::PriorEpochScope>,
        Vec<PersistedEvent>,
    )> {
        Self::reconcile_prior_epoch_closes(self, writer, journal, after, deadline)
    }
    fn release_lab_pin(
        &mut self,
        target: actingcommand_contract::LabPinReleaseTarget,
        request: actingcommand_contract::TerminalEvent,
    ) -> GlobalLedgerResult<(
        actingcommand_contract::LabPinReleaseResult,
        Vec<PersistedEvent>,
    )> {
        Self::release_lab_pin(self, target, request)
    }
    fn resolve_artifact(
        &self,
        selection: &super::LedgerArtifactSelection,
        deadline: std::time::Instant,
    ) -> GlobalLedgerResult<super::ResolvedLedgerArtifact> {
        Self::resolve_artifact(self, selection, deadline)
    }
    fn retention_candidates(
        &self,
        after: Option<actingcommand_contract::ArtifactId>,
    ) -> GlobalLedgerResult<super::ArtifactRetentionCandidates> {
        Self::retention_candidates(self, after)
    }
    fn retain_live_objects_chunk(
        &mut self,
        live: &std::collections::BTreeSet<actingcommand_contract::ArtifactId>,
        cursor: Option<super::LiveFramesCursor>,
        max_objects: usize,
    ) -> super::LiveFramesChunk {
        // The first chunk's head bounds the objects every chunk of this trim may drop.
        let position = cursor.map_or((None, self.latest_sequence()), |cursor| {
            (Some(cursor.after()), cursor.as_of())
        });
        self.retention
            .retain_live_objects_chunk(live, position, max_objects)
    }
    fn read_point(
        &self,
        previous: Option<&super::reader_pool::ReadPoint>,
    ) -> Option<super::reader_pool::ReadPoint> {
        let (head_hash, marker_state) = self.backend.read_extent()?;
        let proofs = match previous {
            Some(previous) if previous.proofs.revision() == self.retention.proof_revision() => {
                Arc::clone(&previous.proofs)
            }
            _ => Arc::new(self.retention.published_proofs()),
        };
        Some(super::reader_pool::ReadPoint {
            head: self.latest_sequence(),
            head_hash: head_hash.map(str::to_owned),
            marker_state,
            proofs,
        })
    }
    #[cfg(test)]
    fn seed_frame_objects_for_test(
        &mut self,
        count: usize,
    ) -> Vec<actingcommand_contract::ArtifactId> {
        let head = self.latest_sequence();
        self.retention.seed_frame_objects_for_test(count, head)
    }
    fn admit_artifact_eviction(
        &mut self,
        guard: actingcommand_artifact_store::ArtifactDeleteGuard,
    ) -> GlobalLedgerResult<(super::ArtifactEvictionAdmission, Vec<PersistedEvent>)> {
        Self::admit_artifact_eviction(self, guard)
    }
    fn finish_artifact_eviction(
        &mut self,
        permit: super::ArtifactEvictionPermit,
        disposition: actingcommand_contract::ArtifactEvictionDisposition,
        outcome: Option<actingcommand_contract::outcome::Outcome>,
    ) -> GlobalLedgerResult<PersistedEvent> {
        Self::finish_artifact_eviction(self, permit, disposition, outcome)
    }
    fn commit_statistics(&self) -> Arc<CommitStatistics> {
        Arc::clone(&self.commit_statistics)
    }

    fn commit_captured(
        &mut self,
        batch: Vec<Captured>,
        identifiers: &IdentifierIssuer,
    ) -> FlushReport {
        Self::commit_captured(self, batch, identifiers)
    }

    fn committed_sequence(&self, event_id: &EventId) -> GlobalLedgerResult<Option<u64>> {
        Self::committed_sequence(self, event_id)
    }

    fn reconcile_scheduled_policy_settlement(
        &mut self,
        execution: PolicyExecutionEventData,
        intent_sequence: Option<u64>,
    ) -> GlobalLedgerResult<(PersistedEvent, Vec<PersistedEvent>)> {
        Self::reconcile_scheduled_policy_settlement(self, execution, intent_sequence)
    }

    fn query_within(
        &self,
        query: &EventQuery,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        Self::query_within(self, query, work, operation)
    }

    fn query_page(
        &self,
        query: &EventQuery,
        range: (u64, u64),
        page_events: usize,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        Self::query_page_within(self, query, range, page_events, work, operation)
    }

    fn latest_sequence(&self) -> u64 {
        Self::latest_sequence(self)
    }

    fn index_list(
        &self,
        role: super::LedgerIndexRole,
        prefixes: &[String],
    ) -> GlobalLedgerResult<super::index_read::LedgerIndexList> {
        Self::index_list(self, role, prefixes)
    }

    fn index_records(
        &self,
        role: super::LedgerIndexRole,
        rows: Vec<super::index_read::StoredIndexRow>,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Vec<super::LedgerIndexRecord>> {
        Self::index_records(self, role, rows, work)
    }

    fn tagged_state(
        &self,
        prefixes: &[String],
        work: &ReadWork,
    ) -> GlobalLedgerResult<super::LedgerTaggedState> {
        Self::tagged_state(self, prefixes, work)
    }

    fn evidence_target_known(
        &self,
        target: &super::LedgerEvidenceTarget,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Option<bool>> {
        Self::evidence_target_known(self, target, work)
    }

    fn artifact_records(
        &self,
        artifacts: &std::collections::BTreeSet<actingcommand_contract::ArtifactId>,
        through: u64,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        Self::read_artifact_records(self, artifacts, (0, through), work)?
            .ok_or_else(|| ReadWork::exceeded(operation))
    }

    fn run_starts(
        &self,
        after: u64,
        through: u64,
    ) -> GlobalLedgerResult<(Vec<super::LedgerRunStart>, u64)> {
        Self::run_starts(self, after, through)
    }

    fn project_view_page(
        &self,
        query: &EventQuery,
        profile: ProjectionProfile,
        request: &RuntimeEventQueryPageRequest,
        observation: &mut Option<LedgerProjectViewObservation>,
        work: &ReadWork,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        if observation.is_some() {
            Self::project_view_page_observed(self, query, profile, request, observation, work)
        } else {
            Self::project_view_page(self, query, profile, request, work)
        }
    }

    fn replay_page(
        &self,
        range: (u64, u64),
        page_events: usize,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<ReplayedPage> {
        Self::replay_page_within(self, range, page_events, work, operation)
    }

    #[cfg(any(test, feature = "test-hooks"))]
    fn hook_root(&self) -> std::path::PathBuf {
        // The gate names its root canonically (`\\?\` on Windows); so does the writer.
        let root = self.backend.material_root();
        root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
    }

    fn close(self) -> GlobalLedgerResult<()> {
        Self::close(self)
    }
}
