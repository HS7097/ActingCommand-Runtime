// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::{LedgerEventMetadata, LedgerEventRead};
use actingcommand_contract::{
    ArtifactEvictionObservation, ArtifactId, EventLinks, FrameId, LedgerEventPosition,
    LedgerMaterialReadState, LedgerReadScope, LedgerReadSource, RequestId, RunId,
    RuntimeEventQueryPage, RuntimeEventQueryPageRequest, Sensitivity,
};
use actingcommand_runtime_database::RuntimeDatabase;

/// An explicit Runtime state root, independent of the stored ledger medium.
#[derive(Debug, Clone)]
pub struct GlobalLedgerEvidenceConfig {
    root: PathBuf,
    budget: Option<(u64, usize, Instant)>,
    material: EvidenceMaterial,
    prefix: Option<u64>,
    /// #422 LN-OFF-1: how `GlobalLedger::open_metadata` reads an SQLite root; the factory values
    /// of the `ledger_observer` keys unless set (`sqlite::OfflineReads`).
    offline: sqlite::OfflineReads,
}
/// How an SQLite opening treats referenced artifact material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EvidenceMaterial {
    /// Every unevicted artifact must verify, or the whole opening fails.
    Required,
    /// Each artifact is verified; a verifier `None` leaves only that artifact Unrecorded.
    PerArtifact,
    /// The verifier is never called.
    NotRead,
}
impl GlobalLedgerEvidenceConfig {
    /// #422 LN-OFF-1 (design-ln-off §4.6, K1): on an SQLite root, `GlobalLedger::open_metadata`
    /// is never unbounded. Without `with_budget` or `with_deadline` its opening ends within the
    /// factory value of `ledger_observer.open_timeout_ms` (600 s) from its start; each later read
    /// of the snapshot (a page, a material fetch) within that of
    /// `ledger_observer.writer_reply_timeout_ms` (10 s) from its own start. Each page returns at
    /// most its request's limit (`MAX_RUNTIME_EVENT_QUERY_EVENTS`, 256 records, at most) and
    /// `MAX_RUNTIME_EVENT_QUERY_RESPONSE_BYTES` (768 KiB), with a cursor to the rest (pending
    /// decision 115); a material fetch returns one record. The other openings keep their own
    /// budgets (`open_evidence` reads whole, LN-OFF-3).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            budget: None,
            material: EvidenceMaterial::Required,
            prefix: None,
            offline: sqlite::OfflineReads::default(),
        }
    }
    /// #422 LN-OFF-1, `open_metadata` on an SQLite root: how many of the newest records its
    /// opening authenticates (`ledger_observer.open_verify_tail_records`, `1..=1000000`; 4 096
    /// unless set). Outside the range the opening is `invalid_ledger_config`.
    pub fn sqlite_open_verify_tail_records(mut self, records: usize) -> Self {
        self.offline.tail_records = records;
        self
    }
    /// #422 LN-OFF-1, `open_metadata` on an SQLite root: the SQLite steps between two looks at a
    /// read's deadline inside a statement (`ledger_observer.read_check_vm_steps`, `1..=1000000`;
    /// 10 000 unless set). Outside the range the opening is `invalid_ledger_config`.
    pub fn sqlite_read_check_vm_steps(mut self, steps: u32) -> Self {
        self.offline.read_check_vm_steps = steps;
        self
    }
    /// #422 LN-OFF-1 (design-ln-off §4.3), `open_metadata` on an SQLite root: a page's work
    /// budget (`ledger_observer.read_budget_ms`, whose factory value is 1 000 ms; non-zero). A page
    /// that spends it answers incomplete with its cursor (`read_budget`, #411 A51), as the
    /// Runtime's pages do; without it a page reads under its deadline alone and is refused whole
    /// when the deadline passes.
    pub fn sqlite_page_read_budget(mut self, budget: Duration) -> Self {
        self.offline.page_read_budget = Some(budget);
        self
    }
    /// SQLite only: authenticates records exactly as the default opening, then verifies
    /// each unevicted artifact separately. When the verifier returns `None`, that artifact
    /// stays `ArtifactAvailability::Unrecorded` and the opening continues; the caller is
    /// responsible for recording and reporting every `None` it returns. Segment roots still
    /// scan all material as before. `GlobalLedgerEvidence::material_checked()` and
    /// `Unrecorded` are the only external signals.
    pub fn sqlite_material_per_artifact(mut self) -> Self {
        self.material = EvidenceMaterial::PerArtifact;
        self
    }
    /// SQLite only: authenticates records exactly as the default opening and never calls
    /// the verifier; unevicted artifacts stay `ArtifactAvailability::Unrecorded` and
    /// `GlobalLedgerEvidence::material_checked()` is false. Segment roots still scan all
    /// material as before.
    pub fn sqlite_material_not_read(mut self) -> Self {
        self.material = EvidenceMaterial::NotRead;
        self
    }
    /// SQLite only (Workflow #363): authenticates the keyed head row, then reads and
    /// authenticates only events `1..=through_sequence` (a migrated ledger also reads
    /// through its cutover completion). Later rows are never read, so this opening does
    /// not establish their integrity, and artifact availability is as of the prefix.
    /// Requires a record path (`sqlite_material_not_read` or
    /// `sqlite_material_per_artifact`); a segment root is read whole, as before. A
    /// `through_sequence` beyond the authenticated head is the request error
    /// `ledger_prefix_beyond_head`.
    pub fn sqlite_prefix(mut self, through_sequence: u64) -> Self {
        self.prefix = Some(through_sequence);
        self
    }
    /// #422 LN-OFF-1: for `open_metadata` on an SQLite root this bounds the opening only (its
    /// deadline in place of the default, its bytes and events on the rows the opening reads);
    /// each later read of the snapshot takes its own deadline when it starts.
    pub fn with_budget(mut self, bytes: u64, events: usize, deadline: Instant) -> Self {
        self.budget = Some((bytes, events, deadline));
        self
    }
    /// Applies one operation deadline while retaining any stricter source limits. #422 LN-OFF-1:
    /// for `open_metadata` on an SQLite root, the opening's deadline (see `with_budget`).
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.budget = Some(artifact_read_budget(self.budget, deadline));
        self
    }
}

/// Verified facts and the actual writer observation, with physical fields kept separate.
pub struct GlobalLedgerEvidence {
    source: EvidenceSource,
    writer: GlobalLedgerWriterMetadataObservation,
    /// Workflow #375: the retention index of the events, built for the first frame view.
    pub(super) frame_index:
        std::sync::OnceLock<(retention::RetentionIndex, projection::EventIndexes)>,
}
enum EvidenceSource {
    Segment(Box<GlobalLedgerReadOnly>),
    Sqlite(Box<SqliteLedgerReadOnly>),
    Records(Box<RecordEvidence>),
}
/// SQLite records authenticated by the metadata opening, with per-artifact material state.
struct RecordEvidence {
    events: Vec<PersistedEvent>,
    indexes: projection::EventIndexes,
    material_checked: bool,
    extent: GlobalLedgerReadExtent,
}

/// What one evidence opening read (Workflow #363). In memory only; never persisted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalLedgerReadExtent {
    /// The last authenticated event: for an SQLite prefix read the declared prefix (or a
    /// migrated root's cutover completion), otherwise the head.
    pub through_sequence: u64,
    /// The source's authenticated head when it was opened.
    pub head_sequence: u64,
    /// Events read and authenticated.
    pub event_count: usize,
    /// Ledger bytes counted by the reader; `None` where the opening does not count them.
    pub ledger_bytes: Option<u64>,
    /// Wall time per phase of an SQLite record-path opening; `None` for other paths.
    pub phases: Option<GlobalLedgerReadPhases>,
}

/// Wall time per phase of an SQLite record-path opening (Workflow #363).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalLedgerReadPhases {
    /// Head authentication and the row reads.
    pub sql_read: Duration,
    /// Row, chain, tag, relation, head and marker authentication.
    pub verify: Duration,
    /// Eviction annotation, retention replay and per-artifact restore.
    pub retention_restore: Duration,
}
impl GlobalLedgerEvidence {
    pub fn events(&self) -> &[PersistedEvent] {
        match &self.source {
            EvidenceSource::Segment(source) => source.events(),
            EvidenceSource::Sqlite(source) => source.events(),
            EvidenceSource::Records(source) => &source.events,
        }
    }
    pub fn query(&self, query: &EventQuery) -> Vec<PersistedEvent> {
        match &self.source {
            EvidenceSource::Segment(source) => source.query(query),
            EvidenceSource::Sqlite(source) => source.query(query),
            EvidenceSource::Records(source) => source.indexes.query(&source.events, query),
        }
    }
    pub fn query_page(
        &self,
        query: &EventQuery,
        after: u64,
        through: u64,
        limit: usize,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        match &self.source {
            EvidenceSource::Segment(source) => source.query_page(query, after, through, limit),
            EvidenceSource::Sqlite(source) => source.query_page(query, after, through, limit),
            EvidenceSource::Records(source) => {
                if !(1..=MAX_QUERY_PAGE_EVENTS).contains(&limit) || after > through {
                    return Err(GlobalLedgerError::request(
                        LedgerCode::InvalidQueryPage.code(),
                        LedgerLocation::QueryReadOnlyEventPage.location(),
                    ));
                }
                Ok(source
                    .indexes
                    .query_page(&source.events, query, after, through, limit))
            }
        }
    }
    /// The sequence of the last event read. For an `sqlite_prefix` opening this is the prefix
    /// end, not the source's head; use `read_extent().head_sequence` for the head.
    pub fn latest_sequence(&self) -> u64 {
        self.events().last().map_or(0, PersistedEvent::sequence)
    }

    pub fn segment(&self) -> Option<&GlobalLedgerReadOnly> {
        match &self.source {
            EvidenceSource::Segment(source) => Some(source),
            EvidenceSource::Sqlite(_) | EvidenceSource::Records(_) => None,
        }
    }
    pub fn backend(&self) -> &'static str {
        match self.source {
            EvidenceSource::Segment(_) => "segment",
            EvidenceSource::Sqlite(_) | EvidenceSource::Records(_) => "sqlite",
        }
    }
    /// False only for an SQLite opening with `sqlite_material_not_read`, whose artifacts
    /// were never verified. Otherwise every artifact without an eviction proof is either
    /// Available or, with `sqlite_material_per_artifact`, Unrecorded after a verifier `None`.
    pub fn material_checked(&self) -> bool {
        match &self.source {
            EvidenceSource::Segment(_) | EvidenceSource::Sqlite(_) => true,
            EvidenceSource::Records(source) => source.material_checked,
        }
    }
    /// The extent of this opening: an SQLite prefix read stops at its declared prefix
    /// below the authenticated head; every other opening reads through the head.
    pub fn read_extent(&self) -> GlobalLedgerReadExtent {
        match &self.source {
            EvidenceSource::Records(source) => source.extent,
            EvidenceSource::Segment(source) => GlobalLedgerReadExtent {
                through_sequence: source.latest_sequence(),
                head_sequence: source.latest_sequence(),
                event_count: source.events().len(),
                ledger_bytes: Some(source.storage_snapshot().read_bytes),
                phases: None,
            },
            EvidenceSource::Sqlite(source) => GlobalLedgerReadExtent {
                through_sequence: source.latest_sequence(),
                head_sequence: source.latest_sequence(),
                event_count: source.events().len(),
                ledger_bytes: None,
                phases: None,
            },
        }
    }
    pub fn writer_metadata(&self) -> &GlobalLedgerWriterMetadataObservation {
        &self.writer
    }
    pub fn read_complete(&self) -> bool {
        self.segment()
            .is_none_or(|source| source.storage_snapshot().read_complete)
    }
    pub fn corrupt_tail(&self) -> Option<&GlobalLedgerCorruptTail> {
        self.segment().and_then(GlobalLedgerReadOnly::corrupt_tail)
    }
    pub fn is_complete(&self) -> bool {
        self.read_complete() && self.corrupt_tail().is_none()
    }
}
/// The events of some event types from `GlobalLedger::open_selected` (Workflow #375 R375-3),
/// each authenticated on its own. Rows of other types were never read.
pub struct GlobalLedgerSelection {
    types: Vec<EventType>,
    events: Vec<PersistedEvent>,
    indexes: projection::EventIndexes,
    head_sequence: u64,
    head_time_unix_ms: Option<u64>,
    latest_time_unix_ms: Option<u64>,
    newest: Vec<Option<PersistedEvent>>,
    newest_complete: bool,
    complete: bool,
    writer: GlobalLedgerWriterMetadataObservation,
}
impl GlobalLedgerSelection {
    /// The authenticated head when opened (not the last selected event).
    pub fn head_sequence(&self) -> u64 {
        self.head_sequence
    }
    /// ROUT-L RL-1c fix 2 (#411 M2): the time of the authenticated head row, the last record;
    /// `None` for an empty ledger.
    pub fn head_time_unix_ms(&self) -> Option<u64> {
        self.head_time_unix_ms
    }
    /// ROUT-L RL-1c fix 2 (#411 M2, A24): the ledger's latest time, its maximum
    /// `timestamp_unix_ms`, when [`GlobalLedgerSelectionExtras::latest_time`] asked for it;
    /// `None` otherwise and for an empty ledger.
    pub fn latest_time_unix_ms(&self) -> Option<u64> {
        self.latest_time_unix_ms
    }
    /// ROUT-L RL-1c fix 2 (#411 M2): the newest matching event of each
    /// [`GlobalLedgerSelectionExtras::newest`] query, in their order; `None` where none matches,
    /// or where its walk ended before it found one ([`GlobalLedgerSelection::newest_complete`]).
    pub fn newest(&self) -> &[Option<PersistedEvent>] {
        &self.newest
    }
    /// RL-1c follow-up (#411 review 2 L1, W1-9): false when a
    /// [`GlobalLedgerSelectionExtras::newest`] walk ended at its most rows
    /// ([`GlobalLedgerSelectionExtras::newest_max_rows`]) or at the deadline before it found its
    /// event or the type's oldest row; that query then answers `None` although an older row may
    /// match. Every other row of the selection was read.
    pub fn newest_complete(&self) -> bool {
        self.newest_complete
    }
    /// ROUT-L RL-1c fix 1 (#411 H1): the selected events, in ledger order.
    pub fn events(&self) -> &[PersistedEvent] {
        &self.events
    }
    /// `query.event_type` must be one of the selected types and `query.view` must be absent;
    /// otherwise the request error `ledger_selection_query_unsupported` (never an empty or
    /// partial result). A view is refused because its Lab relation is decided from events of
    /// other types.
    pub fn query(&self, query: &EventQuery) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        let selected = query
            .event_type
            .is_some_and(|event_type| self.types.contains(&event_type));
        if !selected || query.view.is_some() {
            return Err(GlobalLedgerError::request(
                LedgerCode::SelectionQueryUnsupported.code(),
                LedgerLocation::QuerySelection.location(),
            ));
        }
        Ok(self.indexes.query(&self.events, query))
    }
    /// False only for a segment root with an incomplete read or a corrupt tail.
    pub fn is_complete(&self) -> bool {
        self.complete
    }
    pub fn writer_metadata(&self) -> &GlobalLedgerWriterMetadataObservation {
        &self.writer
    }
}

/// ROUT-L RL-1c fix 2 (#411 M2): what a selected opening (`GlobalLedger::open_selected_within`)
/// reads besides the rows of its types, in the same read transaction and within the same budget.
#[derive(Debug, Clone, Default)]
pub struct GlobalLedgerSelectionExtras {
    /// Queries each answered by its newest matching event alone
    /// ([`GlobalLedgerSelection::newest`]): the rows of the query's `event_type` are read newest
    /// first through the type index, each authenticated on its own, until one matches; only that
    /// one is kept. Each query names an `event_type` and no `view`; otherwise the request error
    /// `ledger_selection_query_unsupported`. RL-1c follow-up (#411 review 2 L1, W1-9): these
    /// walks are read last; one that reaches the deadline ends there without a row and the
    /// selection keeps every other row it read ([`GlobalLedgerSelection::newest_complete`]).
    pub newest: Vec<EventQuery>,
    /// RL-1c follow-up (#411 review 2 L1, W1-9): the most rows one `newest` walk reads; having
    /// read them without a match it ends without a row ([`GlobalLedgerSelection::newest_complete`]
    /// false). `None`: every row of the type. A segment root is read whole and has no such bound.
    pub newest_max_rows: Option<usize>,
    /// Whether the ledger's latest time is read ([`GlobalLedgerSelection::latest_time_unix_ms`],
    /// #411 A24): the row of the maximum `timestamp_unix_ms`, through the time index, one row
    /// authenticated on its own.
    pub latest_time: bool,
}

/// A `newest` query must name its event type and no view.
pub(super) fn check_newest_query(query: &EventQuery) -> GlobalLedgerResult<()> {
    if query.event_type.is_none() || query.view.is_some() {
        return Err(GlobalLedgerError::request(
            LedgerCode::SelectionQueryUnsupported.code(),
            LedgerLocation::QuerySelection.location(),
        ));
    }
    Ok(())
}

/// What a range opening (`GlobalLedger::open_range`, Workflow #411 A4) reads.
#[derive(Debug, Clone)]
pub struct GlobalLedgerRangeRequest {
    /// The query the events must match; `view` must be absent.
    pub query: EventQuery,
    /// Only rows after this sequence are read.
    pub after_sequence: u64,
    /// The last row that may be read; `None`, or a value beyond it, means the authenticated
    /// head of the read transaction.
    pub through_sequence: Option<u64>,
    /// The read stops once this many rows match.
    pub matches: usize,
    /// Whether the matching events carry their eviction proofs, read from the eviction rows
    /// after the last row read.
    pub eviction_proofs: bool,
}

/// The matching events of a range opening (Workflow #411 A4), each authenticated on its own.
pub struct GlobalLedgerRangeRead {
    events: Vec<PersistedEvent>,
    head_sequence: u64,
}
impl GlobalLedgerRangeRead {
    /// The matching events in ledger order, at most `matches` of them.
    pub fn events(&self) -> &[PersistedEvent] {
        &self.events
    }
    pub fn into_events(self) -> Vec<PersistedEvent> {
        self.events
    }
    /// The authenticated head of the read transaction (not the last event read).
    pub fn head_sequence(&self) -> u64 {
        self.head_sequence
    }
}

/// Selects an artifact only from one committed event's original artifact set.
#[derive(Debug, Clone)]
pub struct LedgerArtifactSelection {
    pub event: LedgerEventPosition,
    pub artifact_id: ArtifactId,
    pub snapshot_position: u64,
    pub sha256: String,
    pub byte_count: u64,
    pub run_id: Option<RunId>,
    pub frame_id: Option<FrameId>,
    pub request_id: Option<RequestId>,
    pub correlation_id: Option<CorrelationId>,
}

impl LedgerArtifactSelection {
    pub(super) fn validate(&self) -> GlobalLedgerResult<()> {
        if self.event.sequence == 0
            || self.event.sequence > self.snapshot_position
            || self.byte_count == 0
        {
            return Err(GlobalLedgerError::request(
                LedgerCode::InvalidArtifactSelection.code(),
                LedgerLocation::ResolveLedgerArtifact.location(),
            ));
        }
        Ok(())
    }
}

/// Ledger-authenticated reference and retention; the referenced bytes remain unverified.
#[derive(Debug, Clone)]
pub struct ResolvedLedgerArtifact {
    event: LedgerEventPosition,
    reference: ProjectedArtifactReference,
    links: EventLinks,
    sensitivity: Sensitivity,
    snapshot_position: u64,
    availability_through: u64,
    eviction: Option<ArtifactEvictionObservation>,
}

impl ResolvedLedgerArtifact {
    pub fn event(&self) -> LedgerEventPosition {
        self.event
    }
    /// The internal object key is for the original ArtifactStore reader, not wire output.
    pub fn reference(&self) -> &ProjectedArtifactReference {
        &self.reference
    }
    pub fn links(&self) -> &EventLinks {
        &self.links
    }
    pub fn sensitivity(&self) -> Sensitivity {
        self.sensitivity
    }
    pub fn snapshot_position(&self) -> u64 {
        self.snapshot_position
    }
    pub fn availability_through(&self) -> u64 {
        self.availability_through
    }
    /// Absence means no eviction fact at this position; material still requires verification.
    pub fn eviction(&self) -> Option<&ArtifactEvictionObservation> {
        self.eviction.as_ref()
    }
}

pub(super) fn artifact_read_budget(
    budget: Option<(u64, usize, Instant)>,
    deadline: Instant,
) -> (u64, usize, Instant) {
    let (bytes, events, source_deadline) = budget.unwrap_or((u64::MAX, usize::MAX, deadline));
    (bytes, events, source_deadline.min(deadline))
}

/// Workflow #395: `budget` with its deadline replaced by `deadline`; byte and event limits stay.
pub(super) fn phase_read_budget(
    budget: Option<(u64, usize, Instant)>,
    deadline: Instant,
) -> (u64, usize, Instant) {
    let (bytes, events, _) = budget.unwrap_or((u64::MAX, usize::MAX, deadline));
    (bytes, events, deadline)
}

/// All events and retention proofs must come from the same fully authenticated source. #422
/// RA-1: `proofs` are the writer's index (the writer's resolution, an offline snapshot's proof
/// set) or the proofs the writer published with the point a reader-pool resolution reads at;
/// `None`, the events' own eviction annotations.
pub(super) fn resolve_artifact_from_events<E: LedgerEventRead>(
    events: &[E],
    selection: &LedgerArtifactSelection,
    through_sequence: u64,
    read_complete: bool,
    deadline: Instant,
    proofs: Option<retention::PageProofs<'_>>,
) -> GlobalLedgerResult<ResolvedLedgerArtifact> {
    let budget = Some(artifact_read_budget(None, deadline));
    read_only::check_read_budget(budget, 0, 0)?;
    selection.validate()?;
    let denied =
        |code| GlobalLedgerError::request(code, LedgerLocation::ResolveLedgerArtifact.location());
    if !read_complete {
        return Err(denied(LedgerCode::LedgerSourceIncomplete.code()));
    }
    if selection.snapshot_position > through_sequence {
        return Err(denied(LedgerCode::ArtifactSnapshotPositionInvalid.code()));
    }
    let position = events
        .binary_search_by_key(&selection.event.sequence, |event| event.sequence())
        .map_err(|_| denied(LedgerCode::ArtifactEventNotFound.code()))?;
    let event = &events[position];
    if event.event_id() != &selection.event.event_id {
        return Err(denied(LedgerCode::ArtifactEventNotFound.code()));
    }
    let reference = event
        .projected_artifacts(true)
        .into_iter()
        .find(|reference| reference.artifact_id == selection.artifact_id)
        .ok_or_else(|| denied(LedgerCode::ArtifactReferenceNotFound.code()))?;
    if reference.sha256 != selection.sha256 || reference.byte_count != selection.byte_count {
        return Err(denied(LedgerCode::ArtifactReferenceMismatch.code()));
    }
    let links = event.links();
    if selection
        .run_id
        .is_some_and(|id| links.run_id() != Some(&id))
        || selection
            .frame_id
            .is_some_and(|id| links.frame_id() != Some(&id))
        || selection
            .request_id
            .is_some_and(|id| links.request_id() != Some(&id))
        || selection
            .correlation_id
            .is_some_and(|id| links.correlation_id() != Some(&id))
    {
        return Err(denied(LedgerCode::ArtifactEventLinksMismatch.code()));
    }
    let proof = match proofs {
        Some(proofs) => proofs.proof(&reference)?,
        None => event
            .artifact_evictions()
            .iter()
            .find(|proof| proof.identity.artifact.artifact_id == reference.artifact_id)
            .cloned(),
    };
    if proof
        .as_ref()
        .is_some_and(|proof| proof.identity.artifact != reference)
    {
        return Err(GlobalLedgerError::fatal(
            LedgerCode::ArtifactIdentityConflict.code(),
            LedgerLocation::ResolveLedgerArtifact.location(),
        ));
    }
    let eviction = proof.and_then(|proof| proof.observation(through_sequence));
    read_only::check_read_budget(budget, 0, 0)?;
    Ok(ResolvedLedgerArtifact {
        event: selection.event,
        reference,
        links: links.clone(),
        sensitivity: event.sensitivity(),
        snapshot_position: selection.snapshot_position,
        availability_through: through_sequence,
        eviction,
    })
}

/// An immutable, authenticated ledger snapshot with reference metadata only.
/// This type exposes projected pages and cannot issue artifact material authority.
/// #422 LN-OFF-1: on an SQLite root it holds a pinned point and no history
/// (`sqlite::SqliteViewSnapshot`); each page and material fetch is one bounded read at that point.
pub struct GlobalLedgerMetadata {
    sqlite: Option<sqlite::SqliteViewSnapshot>,
    events: Vec<LedgerEventMetadata>,
    repair_count: Option<usize>,
    indexes: projection::EventIndexes,
    through_sequence: u64,
    writer: GlobalLedgerWriterMetadataObservation,
    backend: &'static str,
    read_complete: bool,
    corrupt_tail: Option<GlobalLedgerCorruptTail>,
    budget: Option<(u64, usize, Instant)>,
}

impl GlobalLedgerMetadata {
    /// Workflow #395: bounds this snapshot's later reads (its view pages and artifact
    /// resolution) by `deadline` in place of the deadline it holds, so an offline reader can
    /// give each phase its own deadline. The opening's byte and event limits stay.
    pub fn set_read_deadline(&mut self, deadline: Instant) {
        self.budget = Some(phase_read_budget(self.budget, deadline));
        if let Some(sqlite) = &mut self.sqlite {
            sqlite.set_read_deadline(deadline);
        }
    }

    /// Resolves this opening's snapshot. Reopen metadata under the material use guard
    /// before rechecking current retention; an old instance cannot observe new facts.
    pub fn resolve_artifact(
        &self,
        selection: &LedgerArtifactSelection,
        deadline: Instant,
    ) -> GlobalLedgerResult<ResolvedLedgerArtifact> {
        // #422 LN-OFF-1: one authenticated point read at the snapshot's pinned point.
        if let Some(sqlite) = &self.sqlite {
            return sqlite.resolve_artifact(selection, deadline);
        }
        let budget = Some(artifact_read_budget(self.budget, deadline));
        read_only::check_read_budget(budget, 0, self.events.len())?;
        let resolved = resolve_artifact_from_events(
            &self.events,
            selection,
            self.through_sequence,
            self.read_complete && self.corrupt_tail.is_none(),
            deadline,
            None,
        )?;
        read_only::check_read_budget(budget, 0, self.events.len())?;
        Ok(resolved)
    }

    pub fn project_view_page(
        &self,
        query: &EventQuery,
        profile: ProjectionProfile,
        request: &RuntimeEventQueryPageRequest,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        if let Some(sqlite) = &self.sqlite {
            return sqlite.project_view_page(query, profile, request);
        }
        self.indexes.project_view_page(
            &self.events,
            query,
            profile,
            request,
            LedgerReadScope {
                source: LedgerReadSource::Offline,
                material_read: LedgerMaterialReadState::NotRequested,
                scanned_through_position: self.through_sequence,
                read_complete: self.read_complete,
                limits: Vec::new(),
            },
            self.through_sequence.into(),
        )
    }
    /// Counts this opening's authenticated, unfiltered events without further I/O.
    /// An incomplete read counts only the verified prefix; inspect `read_complete`,
    /// `corrupt_tail` and `latest_sequence` for its boundary. #422 LN-OFF-1: on an SQLite root
    /// it is the pinned head, whose records `1..=head` the opening found contiguous; it read and
    /// authenticated only the newest of them (`ledger_observer.open_verify_tail_records`), and
    /// each other record is authenticated when a read reads it.
    pub fn event_count(&self) -> usize {
        match &self.sqlite {
            Some(sqlite) => usize::try_from(sqlite.head()).unwrap_or(usize::MAX),
            None => self.events.len(),
        }
    }

    /// Counts the segment opening's repair records, including incomplete repairs.
    /// SQLite has no repair-log source and returns `None`. The repair log does not
    /// share the event snapshot's sequence boundary.
    pub fn repair_count(&self) -> Option<usize> {
        self.repair_count
    }

    pub fn latest_sequence(&self) -> u64 {
        self.through_sequence
    }
    pub fn read_complete(&self) -> bool {
        self.read_complete
    }
    pub fn writer_metadata(&self) -> &GlobalLedgerWriterMetadataObservation {
        &self.writer
    }
    pub fn backend(&self) -> &'static str {
        self.backend
    }
    pub fn corrupt_tail(&self) -> Option<&GlobalLedgerCorruptTail> {
        self.corrupt_tail.as_ref()
    }
}

impl GlobalLedger {
    /// Resolves a reference and current retention. Queue/system waits retain their existing
    /// limits; the deadline is cooperative.
    ///
    /// #422 RA-1: the reader pool answers it, off the writer thread, as it answers the view pages
    /// (QR-1): one authenticated point read at the point the writer last published (its committed
    /// head, head hash, marker and eviction proofs), on a reader's own read-only connection, so a
    /// resolution never waits behind the writer's work and never holds it. Its answers and
    /// refusals are the writer's at that head. A ledger without a reader pool, or whose readers
    /// all ended, resolves on the writer queue as before; a writer that ended answers no
    /// resolution, as when it resolved them itself.
    pub fn resolve_artifact(
        &self,
        selection: LedgerArtifactSelection,
        deadline: Instant,
    ) -> GlobalLedgerResult<ResolvedLedgerArtifact> {
        selection.validate()?;
        let budget = Some(artifact_read_budget(None, deadline));
        read_only::check_read_budget(budget, 0, 0)?;
        let resolved = match self.reader_pool.as_ref().filter(|pool| pool.serving()) {
            Some(pool) => {
                if self.writer.as_ref().is_none_or(JoinHandle::is_finished) {
                    return Err(GlobalLedgerError::fatal(
                        LedgerCode::WriterUnavailable.code(),
                        LedgerLocation::ResolveLedgerArtifact.location(),
                    ));
                }
                let receiver = pool.submit_resolution(selection, deadline, self.reply_timeout)?;
                reader_pool::ReaderPool::receive_resolution(&receiver, self.reply_timeout)??
            }
            None => self.resolve_artifact_on_writer(selection, deadline)?,
        };
        read_only::check_read_budget(budget, 0, 0)?;
        Ok(resolved)
    }

    /// #422 RA-1, tests: the resolution on the writer thread even when the reader pool runs, the
    /// answer a pool's resolution is compared with.
    #[cfg(test)]
    pub(crate) fn resolve_artifact_on_writer_for_test(
        &self,
        selection: LedgerArtifactSelection,
        deadline: Instant,
    ) -> GlobalLedgerResult<ResolvedLedgerArtifact> {
        selection.validate()?;
        self.resolve_artifact_on_writer(selection, deadline)
    }

    /// The resolution on the original writer queue: a ledger without a reader pool or (#422
    /// RA-1) whose readers all ended, and tests comparing the pool's answers with the writer's.
    fn resolve_artifact_on_writer(
        &self,
        selection: LedgerArtifactSelection,
        deadline: Instant,
    ) -> GlobalLedgerResult<ResolvedLedgerArtifact> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ResolveLedgerArtifact.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::ResolveArtifact {
                selection: Box::new(selection),
                deadline,
                response,
            },
            LedgerLocation::ResolveLedgerArtifact.location(),
        )?;
        receive_response(
            receiver,
            LedgerLocation::ResolveLedgerArtifact.location(),
            self.reply_timeout,
        )?
    }

    /// Reads ledger records and their integrity data without opening referenced artifacts.
    /// Its projected views read through the head, so `sqlite_prefix` is refused.
    ///
    /// #422 LN-OFF-1 (design-ln-off option A): on an SQLite root the database is opened without
    /// the whole-file check and the opening makes only the Runtime writer open's checks, plus
    /// contiguity: the keyed meta row (head, head hash, `ready` marker), the stored rows
    /// `1..=head`, and the newest `ledger_observer.open_verify_tail_records` records, each
    /// authenticated and chained to the head hash; then the eviction intent and outcome records,
    /// each authenticated, as the proof set; and pins that point. Older records are authenticated
    /// when a page or a material fetch reads them; the migrated prefix is not checked. Every read
    /// is bounded (`GlobalLedgerEvidenceConfig::new`). A root whose writer runs is read at the
    /// pinned point in short read transactions (pending decision 115, A).
    pub fn open_metadata(
        config: GlobalLedgerEvidenceConfig,
    ) -> GlobalLedgerResult<GlobalLedgerMetadata> {
        if config.prefix.is_some() {
            return Err(GlobalLedgerError::request(
                LedgerCode::LedgerPrefixUnsupported.code(),
                LedgerLocation::OpenLedgerMetadata.location(),
            ));
        }
        let ledger_root = config.root.join("ledger");
        let database_exists = config
            .root
            .join(actingcommand_runtime_database::DATABASE_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceDatabase.location(),
                    &error,
                )
            })?;
        let key_exists = config
            .root
            .join(actingcommand_runtime_database::INTEGRITY_KEY_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceKey.location(),
                    &error,
                )
            })?;
        if database_exists || key_exists {
            // #422 LN-OFF-1: no whole-file `quick_check`; the opening reads what it checks.
            let database = RuntimeDatabase::open_existing_unchecked(&config.root)?;
            if sqlite::has_schema(&database)? {
                config.offline.validate()?;
                let budget = match config.budget {
                    Some(budget) => budget,
                    None => {
                        let now = Instant::now();
                        (
                            u64::MAX,
                            usize::MAX,
                            now.checked_add(config.offline.open_timeout).unwrap_or(now),
                        )
                    }
                };
                let sqlite =
                    sqlite::SqliteViewSnapshot::open(Arc::new(database), budget, config.offline)?;
                let through_sequence = sqlite.head();
                let writer = read_only::read_writer_metadata(&ledger_root)?;
                return Ok(GlobalLedgerMetadata {
                    sqlite: Some(sqlite),
                    indexes: projection::EventIndexes::default(),
                    events: Vec::new(),
                    repair_count: None,
                    through_sequence,
                    writer,
                    backend: "sqlite",
                    read_complete: true,
                    corrupt_tail: None,
                    budget: config.budget,
                });
            }
        }
        let mut segment_config = GlobalLedgerReadOnlyConfig::new(ledger_root);
        segment_config.budget = config.budget;
        let source = read_only::open_metadata(segment_config)?;
        Ok(GlobalLedgerMetadata {
            sqlite: None,
            through_sequence: source
                .events
                .last()
                .map_or(0, LedgerEventMetadata::sequence),
            indexes: projection::EventIndexes::from_events(&source.events),
            events: source.events,
            repair_count: Some(source.repairs.len()),
            writer: source.writer_metadata,
            backend: "segment",
            read_complete: source.storage_snapshot.read_complete && source.corrupt_tail.is_none(),
            corrupt_tail: source.corrupt_tail,
            budget: config.budget,
        })
    }

    /// #285 S2: whether [`GlobalLedger::open_evidence`] of `state_root` may be made, asked before it
    /// by a caller whose root can be a large one: that opening checks the whole state database file
    /// and, without a prefix, keeps every record in memory, with no limit of its own. Files longer
    /// than `limit_bytes` together are the request error `state_database_whole_read_too_large`, its
    /// values the bytes measured and the limit (`RuntimeDatabase::admit_whole_read`). Only the
    /// files' lengths are looked at: nothing is opened. A root without an SQLite database is
    /// admitted; its segments are read as before.
    pub fn admit_whole_read(state_root: &Path, limit_bytes: u64) -> GlobalLedgerResult<()> {
        let database_exists = state_root
            .join(actingcommand_runtime_database::DATABASE_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceDatabase.location(),
                    &error,
                )
            })?;
        if !database_exists {
            return Ok(());
        }
        RuntimeDatabase::admit_whole_read(state_root, limit_bytes).map_err(|error| {
            let too_large = error.code()
                == actingcommand_runtime_database::DatabaseCode::StateDatabaseWholeReadTooLarge
                    .code();
            let mut refused = GlobalLedgerError::from(error);
            refused.terminal &= !too_large;
            refused
        })
    }

    /// Select the medium from formal metadata in an explicitly supplied state root.
    pub fn open_evidence<F>(
        config: GlobalLedgerEvidenceConfig,
        mut verifier: F,
    ) -> GlobalLedgerResult<GlobalLedgerEvidence>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        // Workflow #363: a prefix leaves later material facts unread, so it needs a record path.
        if config.prefix.is_some() && config.material == EvidenceMaterial::Required {
            return Err(GlobalLedgerError::request(
                LedgerCode::InvalidEvidencePrefix.code(),
                LedgerLocation::OpenRuntimeEvidence.location(),
            ));
        }
        let ledger_root = config.root.join("ledger");
        let database_path = config
            .root
            .join(actingcommand_runtime_database::DATABASE_FILE);
        let database_exists = database_path.try_exists().map_err(|error| {
            GlobalLedgerError::io(
                LedgerCode::LedgerIo.code(),
                LedgerLocation::InspectEvidenceDatabase.location(),
                &error,
            )
        })?;
        let key_exists = config
            .root
            .join(actingcommand_runtime_database::INTEGRITY_KEY_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceKey.location(),
                    &error,
                )
            })?;
        if database_exists || key_exists {
            let database = RuntimeDatabase::open_existing(&config.root, true)?;
            if sqlite::has_schema(&database)? {
                if config.material == EvidenceMaterial::Required {
                    let source =
                        SqliteLedgerReadOnly::open_formal(&database, config.budget, &mut verifier)?;
                    let writer = read_only::read_writer_metadata(&ledger_root)?;
                    return Ok(GlobalLedgerEvidence {
                        source: EvidenceSource::Sqlite(Box::new(source)),
                        writer,
                        frame_index: std::sync::OnceLock::new(),
                    });
                }
                // The same record authentication, ready marker and eviction annotation as
                // `open_metadata` made before LN-OFF-1 (`sqlite::read_metadata`, every record);
                // material is then restored one artifact at a time. With a
                // prefix, records, retention and availability stop at the prefix.
                let (metadata, read) =
                    sqlite::read_metadata(&database, config.budget, config.prefix)?;
                let restore_started = Instant::now();
                let mut check = |count| read_only::check_read_budget(config.budget, 0, count);
                let retention =
                    retention::RetentionIndex::from_events_checked(&metadata, &mut check)?;
                let material_checked = config.material == EvidenceMaterial::PerArtifact;
                let mut material_verifier = material_checked.then_some(&mut verifier);
                let mut events = Vec::with_capacity(metadata.len());
                for event in metadata {
                    check(events.len() + 1)?;
                    events.push(retention.restore_metadata(event, &mut material_verifier)?);
                }
                let extent = GlobalLedgerReadExtent {
                    through_sequence: read.through_sequence,
                    head_sequence: read.head_sequence,
                    event_count: events.len(),
                    ledger_bytes: Some(read.bytes),
                    phases: Some(GlobalLedgerReadPhases {
                        sql_read: read.sql_read,
                        verify: read.verify,
                        retention_restore: read.annotate + restore_started.elapsed(),
                    }),
                };
                let writer = read_only::read_writer_metadata(&ledger_root)?;
                return Ok(GlobalLedgerEvidence {
                    source: EvidenceSource::Records(Box::new(RecordEvidence {
                        indexes: projection::EventIndexes::from_events(&events),
                        events,
                        material_checked,
                        extent,
                    })),
                    writer,
                    frame_index: std::sync::OnceLock::new(),
                });
            }
        }
        let mut segment_config = GlobalLedgerReadOnlyConfig::new(ledger_root);
        segment_config.budget = config.budget;
        let source = Self::open_read_only(segment_config, verifier)?;
        let writer = source.writer_metadata().clone();
        Ok(GlobalLedgerEvidence {
            source: EvidenceSource::Segment(Box::new(source)),
            writer,
            frame_index: std::sync::OnceLock::new(),
        })
    }

    /// Workflow #375 R375-3: the events of `event_types`, each authenticated on its own,
    /// with the keyed head row and sequence contiguity. Rows of other types are never read,
    /// so this opening does not establish their integrity; artifacts are restored
    /// Unrecorded and no retention state is derived. The database is opened without the
    /// whole-file check (`RuntimeDatabase::open_existing_unchecked`, R375-3 v1.2). A segment
    /// root is read whole, as `open_evidence` with `sqlite_material_not_read`.
    pub fn open_selected(
        root: impl Into<PathBuf>,
        event_types: &[EventType],
        deadline: Instant,
    ) -> GlobalLedgerResult<GlobalLedgerSelection> {
        Self::open_selected_within(
            root,
            event_types,
            &GlobalLedgerSelectionExtras::default(),
            usize::MAX,
            deadline,
        )
    }

    /// ROUT-L RL-1c fix 1 (#411 H1): [`GlobalLedger::open_selected`] that also holds at most
    /// `max_events` rows: the read stops at the row after them (counting the head row), as it
    /// stops at `deadline`, with the request error `ledger_read_budget_exceeded`. A segment root
    /// is read whole within the same budget. RL-1c fix 2 (#411 M2): it also reads `extras`, in
    /// the same transaction and budget; a row it keeps counts among the rows held.
    pub fn open_selected_within(
        root: impl Into<PathBuf>,
        event_types: &[EventType],
        extras: &GlobalLedgerSelectionExtras,
        max_events: usize,
        deadline: Instant,
    ) -> GlobalLedgerResult<GlobalLedgerSelection> {
        for query in &extras.newest {
            check_newest_query(query)?;
        }
        let root = root.into();
        let budget = Some((u64::MAX, max_events, deadline));
        let ledger_root = root.join("ledger");
        let database_exists = root
            .join(actingcommand_runtime_database::DATABASE_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceDatabase.location(),
                    &error,
                )
            })?;
        let key_exists = root
            .join(actingcommand_runtime_database::INTEGRITY_KEY_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceKey.location(),
                    &error,
                )
            })?;
        if database_exists || key_exists {
            let database = RuntimeDatabase::open_existing_unchecked(&root)?;
            if sqlite::has_schema(&database)? {
                let read = sqlite::read_selected(&database, event_types, extras, budget)?;
                let into_event = |event: LedgerEventMetadata| {
                    event
                        .into_event_with_artifact_availability(&mut |_| Ok(None))
                        .map_err(|error| {
                            GlobalLedgerError::fatal(
                                error.code(),
                                LedgerLocation::ValidatePersistedEvent.location(),
                            )
                        })
                };
                // RL-1c follow-up (#411 review 2 L1, W1-9): once a newest-first walk stopped at
                // the deadline, the rows read before it are kept: they are converted without
                // another look at the deadline (their count was checked as each was read).
                let budget = if read.deadline_passed { None } else { budget };
                let mut events = Vec::with_capacity(read.events.len());
                for event in read.events {
                    read_only::check_read_budget(budget, 0, events.len() + 1)?;
                    events.push(into_event(event)?);
                }
                let mut newest = Vec::with_capacity(read.newest.len());
                for event in read.newest {
                    newest.push(event.map(into_event).transpose()?);
                }
                read_only::check_read_budget(
                    budget,
                    0,
                    events.len() + newest.iter().flatten().count(),
                )?;
                let writer = read_only::read_writer_metadata(&ledger_root)?;
                return Ok(GlobalLedgerSelection {
                    types: event_types.to_vec(),
                    indexes: projection::EventIndexes::from_events(&events),
                    events,
                    head_sequence: read.head_sequence,
                    head_time_unix_ms: read.head_time_unix_ms,
                    latest_time_unix_ms: read.latest_time_unix_ms,
                    newest,
                    newest_complete: read.newest_complete,
                    complete: true,
                    writer,
                });
            }
        }
        let source = Self::open_evidence(
            GlobalLedgerEvidenceConfig::new(root)
                .sqlite_material_not_read()
                .with_budget(u64::MAX, max_events, deadline),
            |_| None,
        )?;
        let all = source.events();
        let events = all
            .iter()
            .filter(|event| event_types.contains(&event.event_type()))
            .cloned()
            .collect::<Vec<_>>();
        let newest = extras
            .newest
            .iter()
            .map(|query| {
                all.iter()
                    .rev()
                    .find(|event| projection::query_matches(query, event))
                    .cloned()
            })
            .collect();
        Ok(GlobalLedgerSelection {
            types: event_types.to_vec(),
            indexes: projection::EventIndexes::from_events(&events),
            events,
            head_sequence: source.latest_sequence(),
            head_time_unix_ms: all.last().map(PersistedEvent::timestamp_unix_ms),
            latest_time_unix_ms: if extras.latest_time {
                all.iter().map(PersistedEvent::timestamp_unix_ms).max()
            } else {
                None
            },
            newest,
            // A segment root is read whole: each walk reads every row it needs.
            newest_complete: true,
            complete: source.is_complete(),
            writer: source.writer_metadata().clone(),
        })
    }

    /// Workflow #411 A4: a range opening of an SQLite root, for the offline `events` page and
    /// `export --performance`. In one read transaction it authenticates the keyed head row, the
    /// contiguity of the stored sequences and the head row, then reads and authenticates only
    /// the rows after `after_sequence` through the bound (`through_sequence`, else the head of
    /// that transaction, never beyond it) in chunks, until `matches` rows match `query`. With
    /// `eviction_proofs` it also reads the eviction intent and outcome rows after the last row
    /// read, each authenticated on its own, and gives the matching events the proofs of their
    /// artifacts (with that head), as the whole opening's retention replay gives them on a valid
    /// ledger. Rows outside these are never read, so this opening does not establish their
    /// integrity; there is no retention replay and no migrated-prefix check. The database is
    /// opened without the whole-file check (`RuntimeDatabase::open_existing_unchecked`).
    /// `None`: the root holds no SQLite ledger; a segment root is read whole by `open_evidence`,
    /// as before. A `query.view` is the request error `ledger_selection_query_unsupported`.
    pub fn open_range(
        root: impl Into<PathBuf>,
        request: &GlobalLedgerRangeRequest,
    ) -> GlobalLedgerResult<Option<GlobalLedgerRangeRead>> {
        Self::open_range_reading(root, request, None)
    }

    /// RL-1c follow-up (#411 L1, W1-9): [`GlobalLedger::open_range`] whose read stops at
    /// `deadline`: the extent check, every row it reads and the head row are checked against it
    /// as they are read, as `open_selected_within` checks its rows, and a read the deadline
    /// passes in is the request error `ledger_read_budget_exceeded`; nothing it read is kept.
    pub fn open_range_within(
        root: impl Into<PathBuf>,
        request: &GlobalLedgerRangeRequest,
        deadline: Instant,
    ) -> GlobalLedgerResult<Option<GlobalLedgerRangeRead>> {
        Self::open_range_reading(root, request, Some((u64::MAX, usize::MAX, deadline)))
    }

    fn open_range_reading(
        root: impl Into<PathBuf>,
        request: &GlobalLedgerRangeRequest,
        budget: Option<(u64, usize, Instant)>,
    ) -> GlobalLedgerResult<Option<GlobalLedgerRangeRead>> {
        // A view's Lab relation is decided from events outside the range.
        if request.query.view.is_some() {
            return Err(GlobalLedgerError::request(
                LedgerCode::SelectionQueryUnsupported.code(),
                LedgerLocation::QuerySelection.location(),
            ));
        }
        let root = root.into();
        let database_exists = root
            .join(actingcommand_runtime_database::DATABASE_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceDatabase.location(),
                    &error,
                )
            })?;
        let key_exists = root
            .join(actingcommand_runtime_database::INTEGRITY_KEY_FILE)
            .try_exists()
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectEvidenceKey.location(),
                    &error,
                )
            })?;
        if !(database_exists || key_exists) {
            return Ok(None);
        }
        let database = RuntimeDatabase::open_existing_unchecked(&root)?;
        if !sqlite::has_schema(&database)? {
            return Ok(None);
        }
        let read = sqlite::read_range(&database, request, budget)?;
        // Every evidence opening reads the writer observation; this one does not report it.
        read_only::read_writer_metadata(&root.join("ledger"))?;
        Ok(Some(GlobalLedgerRangeRead {
            events: read.events,
            head_sequence: read.head_sequence,
        }))
    }
}
