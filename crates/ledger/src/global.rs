// SPDX-License-Identifier: AGPL-3.0-only

//! Recoverable single-writer storage for the global Runtime event ledger.

mod evidence;
mod migration;
mod planning;
pub use evidence::{
    GlobalLedgerEvidence, GlobalLedgerEvidenceConfig, GlobalLedgerMetadata, GlobalLedgerRangeRead,
    GlobalLedgerRangeRequest, GlobalLedgerReadExtent, GlobalLedgerReadPhases,
    GlobalLedgerSelection, LedgerArtifactSelection, ResolvedLedgerArtifact,
};
pub use planning::{PlanningSignalRecoveryPage, verify_transaction_planning_page};
mod projection;
mod read_only;
mod retention;
pub use retention::{
    ArtifactEvictionAdmission, ArtifactEvictionPermit, ArtifactRetentionCandidates,
    FrameErrorPoint, FrameRetentionClass, FrameRetentionFrame, FrameRetentionSwitches,
    FrameRetentionView, KeptFrameFolder, LedgerOpenTiming, LedgerOwnerReadLine, LiveFramesChunk,
    LiveFramesCursor, OwnerReadFull, live_frame_ids,
};
// #422 QR-1: the reader pool that answers view pages on read-only connections of its own.
mod reader_pool;
mod sqlite;
mod storage;
mod store;
// Workflow #383 AO-1: retry, dump, fatal stop and import (`contracts/ledger-observer.md` §9).
mod write_failure;
// Workflow #383 AO-2: the capture queue, the flush of its batches and the index table
// (`contracts/ledger-observer.md` §2.1, §7, §8, §11).
mod capture;
mod flush;
// LN-5 (#422, LEAN-L): the history is read from the store on demand.
mod history;
// #422 LN-7c C: what an evidence read confirmation names.
pub use history::LedgerEvidenceTarget;
mod index;
// Workflow #422 LN-4: the start's checked read of the index table (§11.5).
mod index_read;
pub use index::instance_fact_state_key;
pub use index_read::{LedgerIndexRecord, LedgerIndexRecords, LedgerIndexRole};
// #411 A51 (R2): the work budget of one read on the writer thread.
mod read_work;
pub use read_work::LedgerReadOverrun;
// Workflow #422 LN-2: the tagged state a start loads (`contracts/ledger-observer.md` §11.5).
mod tagged;
pub use capture::{
    DEFAULT_TAG_WORKBENCH_PATTERNS, LedgerCaptureHandle, LedgerCapturePolicy, LedgerCaptureStatus,
    workbench_patterns_tag,
};
pub use tagged::{LedgerTaggedRecord, LedgerTaggedState};
// The capture queue's tiers are the shared watermark arithmetic (§7.1).
pub use actingcommand_artifact_store::WatermarkRatios;
// #285 S2: the most an offline command reads whole unless its caller asks for more.
pub use actingcommand_runtime_database::WHOLE_READ_LIMIT_BYTES;
pub use migration::*;
#[cfg(any(test, feature = "test-hooks"))]
pub use sqlite::after_release_baseline_head_for_test;
// LN-1 (Workflow #422): the synthetic ledger's batch commit, for `crate::synthetic`.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) use sqlite::synthetic::{AppendedBatch, SyntheticAppender};
// Workflow #285 R2: a ledger with reclaimed records, made by hand for tests here and in other crates.
#[cfg(any(test, feature = "test-hooks"))]
pub use sqlite::reclaimed::for_test::{
    ReclaimForTest, reclaim_facts_through_for_test, reclaim_for_test,
};
// LN-9 (#422, LEAN-L §6): the paced background scrub of the Runtime's writer.
#[cfg(any(test, feature = "test-hooks"))]
pub use sqlite::scrub::SteppingScrubClock;
pub use sqlite::scrub::{
    LedgerScrubClock, LedgerScrubPolicy, LedgerScrubProgressPolicy, LedgerScrubStop,
    LedgerTableCheckLimits,
};
// The background copy of the write-ahead log, and what the storage threads hand to actingd.
pub use sqlite::wal_checkpoint::{LedgerStorageReport, LedgerWalPolicy};
// Since 0.12.205: the reads of a report that answers by its deadline with what it read.
pub use sqlite::report_read::{
    DEFAULT_REPORT_CHECK_VM_STEPS, LedgerReportEnd, LedgerReportLink, LedgerReportOrder,
    LedgerReportReader, LedgerReportRows, LedgerReportWalk, LedgerTaskDispatches,
};
// Workflow #468 S2a: what the run index's background fill and the writer hand to actingd.
pub use sqlite::run_facts::{LedgerRunFactsLine, LedgerRunFactsReport};
// Workflow #468 S4b: the hold of the run index's fill, for a Runtime host's tests.
#[cfg(any(test, feature = "test-hooks"))]
pub use sqlite::run_facts::LedgerRunFactsClockGate;
// Workflow #285 M1: the records and bytes of each event type by segment, and what the writer says
// about counting them.
pub use sqlite::usage_tally::{
    LedgerUsageCount, LedgerUsageSegment, LedgerUsageTally, LedgerUsageTallyLine,
};
// Workflow #285 (since 0.12.206): where a time stands among the records and where a run's lie, and on
// which side of a sequence a record lies that may be gone.
pub use sqlite::point_read::{LedgerRecordSide, LedgerRunSpan, LedgerSequenceAt};
// #422 LN-7c Q (final-query §1): the frame cleaner's ledger query.
pub use sqlite::frame_query::{
    DiagnosticAnswer, DiagnosticQueryAction, EvidenceCovers, EvidenceTarget, FrameChanges,
    FrameConfirmation, FrameQuery, FrameQueryAction, FrameQueryCheck, FrameQueryCheckSettings,
    FrameQueryFrame, FrameQueryOutcome, FrameQuerySettings, FrameQueryStop, FrameWaits,
    KeptFrameAnswer, LiveFrameAnswer, OpenRun, evidence_covers,
};
pub use sqlite::{
    RELEASE_BASELINE_STATE_KEY, ReleaseLedgerSourceReference, SqliteLedgerReadOnly,
    VerifiedReleaseLedgerSource, capture_release_source_reference, read_release_baseline_source,
    refuse_unsupported_ledger_format, verify_release_source_reference, verify_transaction_event,
};
pub use write_failure::{
    LEDGER_DUMP_FILE_NAME, LEDGER_DUMP_VERSION, LedgerFailurePlan, LedgerFailureSink,
    LedgerMonotonicClock, LedgerOwnerReadReport, LedgerReadOverrunReport, LedgerWritePolicy,
    fallback_dump_path,
};

pub(crate) use projection::query_matches;

// Read-only performance views accompany ledger-owned persisted events.
pub use actingcommand_contract::{
    PerformanceLedgerSample, PerformanceProcessOwnership, PerformanceProcessSummary,
};

pub use read_only::{
    GlobalLedgerCorruptTail, GlobalLedgerReadOnly, GlobalLedgerReadOnlyConfig,
    GlobalLedgerRepairRecord, GlobalLedgerStorageSnapshot, GlobalLedgerWriterMetadata,
    GlobalLedgerWriterMetadataObservation,
};

use crate::PersistedEvent;
use crate::codes::{LedgerCode, LedgerLocation};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{CauseRelation, Code, IoKind, Location, Outcome};
use actingcommand_contract::{
    CorrelationId, EventId, EventQuery, EventType, IdentifierIssuer, PerformanceLedgerUnavailable,
    PolicyExecutionEventData, ProjectedArtifactReference, ProjectedEvent, ProjectionProfile,
    RuntimeEventQueryPage, RuntimeEventQueryPageRequest, SanitizationError, SanitizedEventDraft,
    SchedulingOutcomeIdentity, SchedulingOutcomeProjection, SecretField, SecretFingerprinter,
    Sha256Fingerprint, SubscriptionCursor, VerifiedArtifactReference,
};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError, Weak,
    mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use storage::ReplayedPage;
#[cfg(test)]
use storage::SegmentStore;
use store::LedgerStore;

/// #422 LN-TUNE: the default of `ledger_observer.writer_reply_timeout_ms`, for a ledger opened
/// without a failure plan that names one (an offline reader, a test). The Runtime's writer takes
/// the configured value through its plan. #402 HS-2b (register §1.274): the contract's
/// `LEDGER_WRITER_REPLY_WAIT_MS` (10 s), the term a client's receipt wait counts for one reply.
const COMMAND_TIMEOUT: Duration =
    Duration::from_millis(actingcommand_contract::LEDGER_WRITER_REPLY_WAIT_MS);
/// #411 A51 (R4): how often a close with a bound looks at the writer and at the clock.
const CLOSE_POLL: Duration = Duration::from_millis(10);
#[cfg(test)]
const DEFAULT_SEGMENT_MAX_BYTES: u64 = 16 * 1024 * 1024;
const DEFAULT_INGRESS_CAPACITY: usize = 256;
const DEFAULT_SUBSCRIPTION_CAPACITY: usize = 64;
const DEFAULT_REPLAY_PAGE_EVENTS: usize = 256;
const MAX_REPLAY_PAGE_EVENTS: usize = 1024;
const MAX_QUERY_PAGE_EVENTS: usize = 1024;

pub type GlobalLedgerResult<T> = Result<T, GlobalLedgerError>;

/// Original append result and optional observations from that same writer command.
pub type LedgerAppendOutcome = (
    GlobalLedgerResult<PersistedEvent>,
    Option<LedgerAppendObservation>,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerAppendStageResult {
    Ok,
    Err,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LedgerAppendObservationState {
    #[default]
    Unobserved,
    Observed,
    Incomplete,
}

/// Process-local Instant endpoints. Incomplete endpoints must not become zero durations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedgerAppendSpan {
    pub state: LedgerAppendObservationState,
    pub started_at: Option<Instant>,
    pub finished_at: Option<Instant>,
    pub result: Option<LedgerAppendStageResult>,
}

impl LedgerAppendSpan {
    fn begin(&mut self, started_at: Instant) {
        self.state = LedgerAppendObservationState::Incomplete;
        self.started_at = Some(started_at);
    }

    fn finish(&mut self, finished_at: Instant, succeeded: bool) {
        self.finished_at = Some(finished_at);
        self.result = Some(if succeeded {
            LedgerAppendStageResult::Ok
        } else {
            LedgerAppendStageResult::Err
        });
        self.state = if self
            .started_at
            .and_then(|started| finished_at.checked_duration_since(started))
            .is_some()
        {
            LedgerAppendObservationState::Observed
        } else {
            LedgerAppendObservationState::Incomplete
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerWriterCommandKind {
    ReconcilePriorEpochCloses,
    ReleaseLabPin,
    ResolveArtifact,
    RetentionCandidates,
    AdmitArtifactEviction,
    FinishArtifactEviction,
    AppendTransaction,
    Append,
    ReconcileScheduledPolicySettlement,
    Query,
    QueryPage,
    ProjectViewPage,
    ProjectSchedulingOutcomes,
    LatestSequence,
    Subscribe,
    ReplayPage,
    Project,
    ProjectPage,
    Shutdown,
    #[cfg(test)]
    TestTerminalFailure,
    #[cfg(test)]
    TestSubscriberCount,
}

/// The immediately preceding completed writer command, without request identities or data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedgerWriterWorkObservation {
    pub command: Option<LedgerWriterCommandKind>,
    /// Original command handling, including reply and cleanup; result is the handler result.
    pub processing: LedgerAppendSpan,
    /// Reply-send return through the end of the original arm, including live delivery.
    /// Ok means this tail returned normally, not that every subscriber accepted an event.
    pub after_reply: LedgerAppendSpan,
    pub reply_result: Option<LedgerAppendStageResult>,
    /// Same-command SQLite view details; absent for other commands/backends.
    pub project_view: Option<LedgerProjectViewObservation>,
}

/// The writer's busiest work in one window (Workflow #381 R6): the window opens at
/// `GlobalLedger::take_writer_peak` and closes at the next one. Process-local, never persisted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedgerWriterPeak {
    /// Writer commands finished in the window.
    pub commands: u64,
    /// The longest command of the window: its kind and its handling time in the writer.
    pub longest: Option<(LedgerWriterCommandKind, Duration)>,
    /// The most events one `Query` or `QueryPage` command returned in the window.
    pub largest_read_events: u64,
    /// `Query` commands of the window that scan the whole Ledger: no index-backed filter and
    /// no lower sequence bound (`EventQuery::default()` and the like).
    pub whole_ledger_queries: u64,
}

/// #422 W1-8 (P29; QR-1 review L-4 follow-up): the view pages the writer's reader pool read
/// since the writer opened, and their times: how many, their sum, the longest and the last one.
/// The writer's statistics hold each page in a peak window only, which the Runtime reads at its
/// start; these are read while it runs (`GlobalLedger::reader_pool_pages`). A page the pool
/// answered without reading it (its caller's deadline passed, the pool was closing) is not
/// among them. Process-local, never persisted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedgerReaderPoolPages {
    pub pages: u64,
    pub total: Duration,
    pub longest: Duration,
    pub last: Duration,
}

impl LedgerReaderPoolPages {
    /// Counts one page read in `elapsed`.
    fn record(&mut self, elapsed: Duration) {
        self.pages = self.pages.saturating_add(1);
        self.total = self.total.saturating_add(elapsed);
        self.longest = self.longest.max(elapsed);
        self.last = elapsed;
    }
}

impl LedgerWriterPeak {
    /// Whether an unpaged `Query` reads the whole Ledger: no lower sequence bound and none of
    /// the index-backed filters (event type, origin module, diagnostic code, instance, links).
    fn scans_whole_ledger(query: &EventQuery) -> bool {
        query.from_sequence.is_none()
            && query.event_type.is_none()
            && query.origin_module.is_none()
            && query.diagnostic_code.is_none()
            && query.instance_id.is_none()
            && query.instance_ids.is_empty()
            && query.request_id.is_none()
            && query.correlation_id.is_none()
            && query.causation_id.is_none()
            && query.task_id.is_none()
            && query.run_id.is_none()
            && query.lease_id.is_none()
            && query.frame_id.is_none()
            && query.action_id.is_none()
            && query.recognition_id.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LedgerProjectViewCount {
    #[default]
    Unobserved,
    Observed(u64),
    Incomplete,
}

impl LedgerProjectViewCount {
    fn from_len(value: usize) -> Self {
        u64::try_from(value).map_or(Self::Incomplete, Self::Observed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerProjectViewReadBudget {
    pub max_bytes: u64,
    pub max_events: LedgerProjectViewCount,
    pub deadline: Instant,
}

/// Fixed process-local stages and sizes of one original SQLite ProjectViewPage call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedgerProjectViewObservation {
    pub admission: LedgerAppendSpan,
    pub connection: LedgerAppendSpan,
    /// Guard-acquired work through explicit transaction close, before mutex-guard Drop.
    pub with_connection: LedgerAppendSpan,
    pub begin_transaction: LedgerAppendSpan,
    pub read_snapshot: LedgerAppendSpan,
    pub verify_snapshot: LedgerAppendSpan,
    pub prepare_events: LedgerAppendSpan,
    pub select_sequences: LedgerAppendSpan,
    pub project_page: LedgerAppendSpan,
    pub commit: LedgerAppendSpan,
    pub rollback: LedgerAppendSpan,
    pub read_budget: Option<LedgerProjectViewReadBudget>,
    pub requested_limit: LedgerProjectViewCount,
    pub selection_limit: LedgerProjectViewCount,
    pub max_page_events: LedgerProjectViewCount,
    pub max_response_bytes: LedgerProjectViewCount,
    pub max_recovery_context_events: LedgerProjectViewCount,
    pub raw_bytes: LedgerProjectViewCount,
    pub raw_event_rows: LedgerProjectViewCount,
    pub raw_link_rows: LedgerProjectViewCount,
    pub raw_artifact_rows: LedgerProjectViewCount,
    pub verified_records: LedgerProjectViewCount,
    pub prepared_events: LedgerProjectViewCount,
    pub selected_sequences: LedgerProjectViewCount,
    pub returned_events: LedgerProjectViewCount,
    pub returned_recovery_groups: LedgerProjectViewCount,
    /// #411 A51: the selection's work: the candidates a Runtime read's index path visited, or
    /// the SQLite virtual-machine steps of an offline read's selection statement.
    pub selection_work: LedgerProjectViewCount,
}

impl LedgerWriterWorkObservation {
    fn replied(&mut self, succeeded: bool) {
        self.after_reply.begin(Instant::now());
        self.reply_result = Some(if succeeded {
            LedgerAppendStageResult::Ok
        } else {
            LedgerAppendStageResult::Err
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LedgerWriterReceiveOrder {
    #[default]
    Unobserved,
    Incomplete,
    BeforeSendReturned,
    AtSendReturn,
    AfterSendReturned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LedgerPreviousWorkRelation {
    #[default]
    Unobserved,
    Incomplete,
    /// Previous processing finished at or before send.started_at.
    CompletedBySendStart,
    /// Previous processing ended after send started and began before send returned.
    OverlapsSend,
    /// Previous processing began at or after send.finished_at.
    StartedAtOrAfterSendReturn,
}

/// Fixed-size, non-persistent observations; only the original reply transports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedgerAppendObservation {
    /// Immediately before send_command through entry into the writer's Append arm.
    pub queue: LedgerAppendSpan,
    /// The original send_command call, paired locally with this command's original reply.
    pub send: LedgerAppendSpan,
    pub writer_receive_order: LedgerWriterReceiveOrder,
    pub previous_writer_work: LedgerWriterWorkObservation,
    pub previous_work_relation: LedgerPreviousWorkRelation,
    /// Writer entry through backend.persist return, including validation and preparation.
    /// An earlier store error ends this span at the store return instead.
    pub persistence: LedgerAppendSpan,
    /// Immediately before backend.persist; None means that call was not observed.
    /// Its return is persistence.finished_at, including on an original backend error.
    pub durable_started_at: Option<Instant>,
    /// Successful backend return through reply construction: retention, indexes,
    /// events, statistics, and the original response preparation/error notification.
    pub publication: LedgerAppendSpan,
}

impl LedgerAppendObservation {
    fn sent(started_at: Instant) -> Self {
        let mut value = Self::default();
        value.queue.begin(started_at);
        value
    }

    fn writer_received(&mut self) {
        let now = Instant::now();
        self.queue.finish(now, true);
        self.persistence.begin(now);
    }

    fn persisted(&mut self, succeeded: bool) {
        let now = Instant::now();
        self.persistence.finish(now, succeeded);
        if succeeded {
            self.publication.begin(now);
        }
    }

    fn reply_ready(&mut self, succeeded: bool) {
        if self.publication.started_at.is_some() {
            self.publication.finish(Instant::now(), succeeded);
        }
    }

    fn with_send(mut self, send: LedgerAppendSpan) -> Self {
        self.send = send;
        self.writer_receive_order =
            match (send.started_at, send.finished_at, self.queue.finished_at) {
                (Some(started), Some(returned), Some(received))
                    if send.state == LedgerAppendObservationState::Observed
                        && self.queue.state == LedgerAppendObservationState::Observed
                        && received.checked_duration_since(started).is_some() =>
                {
                    match received.cmp(&returned) {
                        std::cmp::Ordering::Less => LedgerWriterReceiveOrder::BeforeSendReturned,
                        std::cmp::Ordering::Equal => LedgerWriterReceiveOrder::AtSendReturn,
                        std::cmp::Ordering::Greater => LedgerWriterReceiveOrder::AfterSendReturned,
                    }
                }
                (_, _, None) => LedgerWriterReceiveOrder::Unobserved,
                _ => LedgerWriterReceiveOrder::Incomplete,
            };
        let previous = self.previous_writer_work.processing;
        self.previous_work_relation = match (
            previous.started_at,
            previous.finished_at,
            send.started_at,
            send.finished_at,
            self.queue.finished_at,
        ) {
            (
                Some(work_start),
                Some(work_end),
                Some(send_start),
                Some(send_end),
                Some(received),
            ) if previous.state == LedgerAppendObservationState::Observed
                && send.state == LedgerAppendObservationState::Observed
                && self.queue.state == LedgerAppendObservationState::Observed
                && received.checked_duration_since(send_start).is_some()
                && received.checked_duration_since(work_end).is_some() =>
            {
                if work_end <= send_start {
                    LedgerPreviousWorkRelation::CompletedBySendStart
                } else if work_start >= send_end {
                    LedgerPreviousWorkRelation::StartedAtOrAfterSendReturn
                } else {
                    LedgerPreviousWorkRelation::OverlapsSend
                }
            }
            _ if previous.state == LedgerAppendObservationState::Unobserved => {
                LedgerPreviousWorkRelation::Unobserved
            }
            _ => LedgerPreviousWorkRelation::Incomplete,
        };
        self
    }
}

/// A ledger failure. Every code and location the ledger raises is registered (`LedgerCode`,
/// `LedgerLocation`, shared contract entries) and built through the typed constructors; the
/// error keeps their spellings because a rolled-back transaction carries the work code of its
/// owner ([`TransactionWorkError`]), which the runtime host fills with its own codes until
/// slice A2b registers them (Workflow #378).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalLedgerError {
    code: &'static str,
    operation: &'static str,
    detail: Option<String>,
    terminal: bool,
    rolled_back_work: Option<Box<TransactionWorkError>>,
    io_kind: Option<LedgerIoKind>,
    /// Workflow #383 AO-1: a write failure (I/O, busy, a full disk) that is read back and tried
    /// again, with the I/O kind it reports; `None` for every other failure (§9.1).
    write_failure: Option<IoKind>,
    /// #411 A51: the failure's outcome with the values its code declares, when the ledger
    /// attaches them (`ledger_close_timeout`); otherwise the failure is its code and operation.
    values: Option<Box<actingcommand_contract::outcome::Outcome>>,
}

/// Closed kind of the `std::io::Error` behind a ledger error; unlisted kinds are `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerIoKind {
    NotFound,
    PermissionDenied,
    AlreadyExists,
    InvalidInput,
    InvalidData,
    TimedOut,
    Interrupted,
    UnexpectedEof,
    Unsupported,
    OutOfMemory,
    Other,
}

impl From<std::io::ErrorKind> for LedgerIoKind {
    fn from(kind: std::io::ErrorKind) -> Self {
        use std::io::ErrorKind;
        match kind {
            ErrorKind::NotFound => Self::NotFound,
            ErrorKind::PermissionDenied => Self::PermissionDenied,
            ErrorKind::AlreadyExists => Self::AlreadyExists,
            ErrorKind::InvalidInput => Self::InvalidInput,
            ErrorKind::InvalidData => Self::InvalidData,
            ErrorKind::TimedOut => Self::TimedOut,
            ErrorKind::Interrupted => Self::Interrupted,
            ErrorKind::UnexpectedEof => Self::UnexpectedEof,
            ErrorKind::Unsupported => Self::Unsupported,
            ErrorKind::OutOfMemory => Self::OutOfMemory,
            _ => Self::Other,
        }
    }
}

/// Error from a named Runtime business owner; only a confirmed SQL rollback exposes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionWorkError {
    pub code: &'static str,
    pub operation: &'static str,
    pub fatal: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionStateObservation {
    Applied,
    Unchanged,
    Unknown,
}

/// Trusted crate adapter. No RPC, CLI, resource or SQL-text callback entry exists.
pub trait LedgerTransactionWork: Send + 'static {
    fn apply(
        &self,
        transaction: &actingcommand_runtime_database::RuntimeTransaction<'_, '_>,
        event: &PersistedEvent,
    ) -> Result<(), TransactionWorkError>;
    fn observe(
        &self,
        transaction: &actingcommand_runtime_database::RuntimeTransaction<'_, '_>,
    ) -> Result<TransactionStateObservation, TransactionWorkError>;
}

/// Workflow #369 E3 (#670 safety net; verification N-1): the codes with which the ledger
/// refuses one run's scheduled settlement after validating that run's facts. Such a refusal is
/// not terminal: the writer keeps running (a completion refused after its execution was
/// appended leaves that execution durable), and a start records the run and carries on. Every
/// other settlement failure (an event id, a sanitize or an action id failure, any storage
/// fault) stays terminal.
pub const SCHEDULED_SETTLEMENT_REFUSALS: [Code; 38] = [
    LedgerCode::ScheduledExecutionRecoveryAdmissionNotUnique.code(),
    LedgerCode::ScheduledExecutionRecoveryClockRegressed.code(),
    LedgerCode::ScheduledExecutionRecoveryConflict.code(),
    LedgerCode::ScheduledExecutionRecoveryDraftInvalid.code(),
    LedgerCode::ScheduledExecutionRecoveryDraftTypeInvalid.code(),
    LedgerCode::ScheduledExecutionRecoveryFactTypeInvalid.code(),
    LedgerCode::ScheduledExecutionRecoveryFailureConflict.code(),
    LedgerCode::ScheduledExecutionRecoveryFailureInvalid.code(),
    LedgerCode::ScheduledExecutionRecoveryFailureSeverityAmbiguous.code(),
    LedgerCode::ScheduledExecutionRecoveryIntentNotUnique.code(),
    LedgerCode::ScheduledExecutionRecoveryInterruptionConflict.code(),
    LedgerCode::ScheduledExecutionRecoveryLeaseNotUnique.code(),
    LedgerCode::ScheduledExecutionRecoveryLinksInvalid.code(),
    LedgerCode::ScheduledExecutionRecoveryNotUnique.code(),
    LedgerCode::ScheduledExecutionRecoveryOrderInvalid.code(),
    LedgerCode::ScheduledExecutionRecoveryOutcomeConflict.code(),
    LedgerCode::ScheduledExecutionRecoveryPayloadConflict.code(),
    LedgerCode::ScheduledExecutionRecoveryReleaseInvalid.code(),
    LedgerCode::ScheduledExecutionRecoveryReleaseNotUnique.code(),
    LedgerCode::ScheduledExecutionRecoverySeverityInvalid.code(),
    LedgerCode::ScheduledExecutionRecoverySuccessConflict.code(),
    LedgerCode::ScheduledExecutionRecoveryTaskRequestNotUnique.code(),
    LedgerCode::ScheduledExecutionRecoveryTerminalNotUnique.code(),
    LedgerCode::ScheduledExecutionRecoveryTimeConflict.code(),
    LedgerCode::ScheduledRecoveryAdmissionNotUnique.code(),
    LedgerCode::ScheduledRecoveryCompletionConflict.code(),
    LedgerCode::ScheduledRecoveryCompletionNotUnique.code(),
    SharedCode::ScheduledRecoveryDraftInvalid.code(),
    LedgerCode::ScheduledRecoveryDraftTypeInvalid.code(),
    LedgerCode::ScheduledRecoveryExecutionLinksConflict.code(),
    LedgerCode::ScheduledRecoveryExecutionNotUnique.code(),
    LedgerCode::ScheduledRecoveryFactTypeInvalid.code(),
    LedgerCode::ScheduledRecoveryIntentNotUnique.code(),
    LedgerCode::ScheduledRecoveryLeaseNotUnique.code(),
    LedgerCode::ScheduledRecoveryLinksInvalid.code(),
    LedgerCode::ScheduledRecoveryPayloadConflict.code(),
    LedgerCode::ScheduledRecoveryReleaseNotUnique.code(),
    LedgerCode::ScheduledRecoveryReleaseOrderInvalid.code(),
];

/// Whether `code` is one of [`SCHEDULED_SETTLEMENT_REFUSALS`] (with test hooks, also the test
/// refusal `scheduled_execution_recovery_refused_for_test`).
pub fn is_scheduled_settlement_refusal_code(code: &str) -> bool {
    SCHEDULED_SETTLEMENT_REFUSALS
        .iter()
        .any(|refusal| refusal.as_str() == code)
        || cfg!(any(test, feature = "test-hooks"))
            && code == LedgerCode::ScheduledExecutionRecoveryRefusedForTest.as_str()
}

/// Workflow #369 E3 (#670 safety net), test hook: the next scheduled settlement of each listed
/// decision is refused, once, as a settlement validation would refuse it
/// (`scheduled_execution_recovery_refused_for_test`).
#[cfg(any(test, feature = "test-hooks"))]
static SETTLEMENT_REFUSALS_FOR_TEST: Mutex<std::collections::BTreeSet<String>> =
    Mutex::new(std::collections::BTreeSet::new());

/// Test hook: refuses the next scheduled settlement of `decision_id` once.
#[cfg(any(test, feature = "test-hooks"))]
pub fn refuse_scheduled_settlement_for_test(decision_id: &str) {
    SETTLEMENT_REFUSALS_FOR_TEST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(decision_id.to_owned());
}

#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn take_settlement_refusal_for_test(decision_id: &str) -> bool {
    SETTLEMENT_REFUSALS_FOR_TEST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(decision_id)
}

impl GlobalLedgerError {
    pub fn rolled_back_work(&self) -> Option<&TransactionWorkError> {
        self.rolled_back_work.as_deref()
    }

    fn work_failure(error: TransactionWorkError) -> Self {
        Self {
            code: error.code,
            operation: error.operation,
            detail: Some(error.detail.clone()),
            terminal: false,
            rolled_back_work: Some(Box::new(error)),
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn operation(&self) -> &'static str {
        self.operation
    }

    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Kind of the `std::io::Error` this error was built from, if any.
    pub fn io_kind(&self) -> Option<LedgerIoKind> {
        self.io_kind
    }

    /// #411 A51: this failure's outcome with its values, when the ledger attached them
    /// (`ledger_close_timeout`: the writer's command in progress, how long it ran and the
    /// bound).
    pub fn outcome_values(&self) -> Option<&actingcommand_contract::outcome::Outcome> {
        self.values.as_deref()
    }

    /// Workflow #383 AO-1: whether this is a write failure (I/O, busy, a full disk) that the
    /// write path reads back and tries again (`contracts/ledger-observer.md` §9.1).
    pub(crate) fn is_write_failure(&self) -> bool {
        self.write_failure.is_some()
    }

    /// The I/O kind a write failure reports.
    pub(crate) fn write_failure_kind(&self) -> Option<IoKind> {
        self.write_failure
    }

    pub fn is_fatal(&self) -> bool {
        self.terminal
    }

    /// A refusal of one run's scheduled settlement ([`SCHEDULED_SETTLEMENT_REFUSALS`]): not
    /// terminal.
    pub(crate) fn settlement_refusal(code: Code, operation: Location) -> Self {
        debug_assert!(
            is_scheduled_settlement_refusal_code(code.as_str()),
            "{code}"
        );
        Self {
            code: code.as_str(),
            operation: operation.as_str(),
            detail: None,
            terminal: false,
            rolled_back_work: None,
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    /// Whether this is a refusal of one run's scheduled settlement: one of the explicit
    /// [`SCHEDULED_SETTLEMENT_REFUSALS`], never terminal.
    pub fn is_scheduled_settlement_refusal(&self) -> bool {
        !self.terminal && is_scheduled_settlement_refusal_code(self.code)
    }

    pub(crate) fn fatal(code: Code, operation: Location) -> Self {
        Self {
            code: code.as_str(),
            operation: operation.as_str(),
            detail: None,
            terminal: true,
            rolled_back_work: None,
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    /// A fatal failure that relays another ledger failure's code and operation, spelled as they
    /// came: a transaction work error's code and operation can be the runtime host's until the
    /// ledger and host channels take `Code` and `Location` together (the A2b/A2c merge
    /// follow-up, Workflow #378).
    pub(crate) fn relayed_fatal(
        relayed_code: &'static str,
        relayed_operation: &'static str,
    ) -> Self {
        Self {
            code: relayed_code,
            operation: relayed_operation,
            detail: None,
            terminal: true,
            rolled_back_work: None,
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    /// Test builds only: the legacy segment store and the test hooks, compiled only for tests,
    /// name their failures with spellings outside the registry (Workflow #378).
    #[cfg(test)]
    pub(crate) fn fatal_untyped(code: &'static str, operation: &'static str) -> Self {
        Self::relayed_fatal(code, operation)
    }

    /// Test builds only: [`Self::fatal_untyped`] for an I/O failure.
    #[cfg(test)]
    pub(crate) fn io_untyped(
        code: &'static str,
        operation: &'static str,
        error: &std::io::Error,
    ) -> Self {
        Self {
            code,
            operation,
            detail: Some(error.to_string()),
            terminal: true,
            rolled_back_work: None,
            io_kind: Some(error.kind().into()),
            write_failure: None,
            values: None,
        }
    }

    /// Test builds only: [`Self::fatal_untyped`] for a JSON failure.
    #[cfg(test)]
    pub(crate) fn json_untyped(
        code: &'static str,
        operation: &'static str,
        error: &serde_json::Error,
    ) -> Self {
        Self {
            code,
            operation,
            detail: Some(format!("line {}, column {}", error.line(), error.column())),
            terminal: true,
            rolled_back_work: None,
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    /// Keeps an inner cause beside the static code and operation.
    pub(crate) fn with_detail(mut self, detail: String) -> Self {
        self.detail = Some(detail);
        self
    }

    /// #422 RB-1: this failure said as a warning of `operation`: its code, never terminal, with
    /// its own operation and detail, and `consequence`, in its detail.
    pub(super) fn into_warning_of(self, operation: Location, consequence: &str) -> Self {
        let cause = match &self.detail {
            Some(detail) => format!("{}: {detail}", self.operation),
            None => self.operation.to_owned(),
        };
        Self {
            operation: operation.as_str(),
            detail: Some(format!("{cause}; {consequence}")),
            terminal: false,
            ..self
        }
    }

    /// #422 LN-7c V: this failure's outcome with the values its code declares (`outcome`, of
    /// this failure's code and operation).
    pub(crate) fn with_outcome(
        mut self,
        outcome: actingcommand_contract::outcome::Outcome,
    ) -> Self {
        self.values = Some(Box::new(outcome));
        self
    }

    /// #411 A51 (R4): `ledger_close_timeout`. The close waited `timeout` on the writer's clock
    /// for the writer to answer its `Shutdown` and end; the writer was still in `work` (the
    /// operation of the command in progress and how long it had run). Terminal: the writer is
    /// left behind, and the Runtime's close ends with it. Incident 12-27: or for the probe at its
    /// dump, `work` then.
    fn close_timed_out(timeout: Duration, work: Option<(Location, u64)>) -> Self {
        let mut outcome =
            actingcommand_contract::outcome::Outcome::new(LedgerCode::LedgerCloseTimeout)
                .operation(LedgerLocation::ShutdownWriter)
                .timeout_ms(timeout);
        let mut detail = format!("timeout_ms={}", timeout.as_millis());
        if let Some((stage, elapsed_ms)) = work {
            outcome = outcome.stage(stage).elapsed_ms(elapsed_ms);
            detail = format!("{detail} stage={stage} elapsed_ms={elapsed_ms}");
        }
        let mut error = Self::fatal(
            LedgerCode::LedgerCloseTimeout.code(),
            LedgerLocation::ShutdownWriter.location(),
        )
        .with_detail(detail);
        error.values = Some(Box::new(outcome));
        error
    }

    pub(crate) fn request(code: Code, operation: Location) -> Self {
        Self {
            code: code.as_str(),
            operation: operation.as_str(),
            detail: None,
            terminal: false,
            rolled_back_work: None,
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    /// #419 SUB-LAG-1 (register §1.261): `subscription_lagged`. A subscriber's live queue was full
    /// when the writer delivered the event at `sequence` (its `ledger_sequence` value): that
    /// subscription ends, and only it. The lag is not a ledger fault, so it is not terminal: the
    /// writer, every other subscriber and the Runtime go on, and the subscriber subscribes again
    /// from its resume cursor ([`LedgerSubscription::resume_cursor`]).
    fn subscription_lagged(sequence: u64) -> Self {
        Self::request(
            LedgerCode::SubscriptionLagged.code(),
            LedgerLocation::DeliverSubscription.location(),
        )
        .with_outcome(
            actingcommand_contract::outcome::Outcome::new(LedgerCode::SubscriptionLagged)
                .operation(LedgerLocation::DeliverSubscription)
                .ledger_sequence(sequence),
        )
    }

    fn io(code: Code, operation: Location, error: &std::io::Error) -> Self {
        Self {
            code: code.as_str(),
            operation: operation.as_str(),
            detail: Some(error.to_string()),
            terminal: true,
            rolled_back_work: None,
            io_kind: Some(error.kind().into()),
            write_failure: None,
            values: None,
        }
    }

    fn json(code: Code, operation: Location, error: &serde_json::Error) -> Self {
        Self {
            code: code.as_str(),
            operation: operation.as_str(),
            detail: Some(format!("line {}, column {}", error.line(), error.column())),
            terminal: true,
            rolled_back_work: None,
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    fn with_close_result(mut self, result: GlobalLedgerResult<()>) -> Self {
        if let Err(secondary) = result {
            let context = format!(
                "close failure {} during {}",
                secondary.code, secondary.operation
            );
            self.detail = Some(match self.detail {
                Some(original) => format!("{original}; {context}"),
                None => context,
            });
        }
        self
    }

    /// The host relays the close's attached outcome as the cause of its ledger failure.
    fn close_outcome(&self) -> Outcome {
        let outcome = self
            .outcome_values()
            .cloned()
            .unwrap_or_else(|| Outcome::relayed(self.code));
        match Location::relayed(self.operation) {
            Some(operation) if outcome.value("operation").is_none() => outcome.operation(operation),
            _ => outcome,
        }
    }

    /// A scrub finding missed by the last poll must survive shutdown. Keep the same
    /// bounded native detail as a live finding, including the table and SQLite result.
    /// A writer, probe or spill failure still comes first, with its original values.
    fn scrub_at_close(self, earlier: GlobalLedgerResult<()>) -> Self {
        let mut cause = self.close_outcome();
        if let Some(detail) = self
            .detail()
            .and_then(actingcommand_contract::LifecycleNativeDetail::bounded)
        {
            cause = cause.caused_by(detail.outcome());
        }
        match earlier {
            Ok(()) => self.with_outcome(cause),
            Err(primary) => {
                let outcome = primary
                    .close_outcome()
                    .joined(CauseRelation::Secondary, cause);
                primary.with_close_result(Err(self)).with_outcome(outcome)
            }
        }
    }

    /// Since 0.12.193: what the write-ahead log's background copy said beside an open that failed,
    /// in its failure's detail.
    fn with_storage_report(mut self, report: &LedgerStorageReport) -> Self {
        let said = format!("{} {}", report.outcome.code().as_str(), report.developer);
        self.detail = Some(match self.detail {
            Some(original) => format!("{original}; {said}"),
            None => said,
        });
        self
    }

    fn terminal(&self) -> bool {
        self.terminal
    }
}

impl fmt::Display for GlobalLedgerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "global ledger error {} during {}",
            self.code, self.operation
        )
    }
}

impl Error for GlobalLedgerError {}

#[derive(Clone)]
pub struct GlobalLedgerConfig {
    root: PathBuf,
    owner_id: String,
    #[cfg(test)]
    segment_max_bytes: u64,
    ingress_capacity: usize,
    subscription_capacity: usize,
    /// Workflow #383 AO-1: how long a caller waits for one writer reply.
    reply_timeout: Duration,
    /// Workflow #383 AO-1: the running Runtime's write-failure state (`with_failure_plan`).
    write_failure: Option<Arc<write_failure::WriteFailureState>>,
    /// Workflow #383 AO-2: the capture queue, the flush batches and the index table
    /// (`ledger_observer.*`; the failure plan's, or the defaults).
    capture_policy: LedgerCapturePolicy,
    /// #411 A51 (R2): the work budget of one read on the writer thread
    /// (`ledger_observer.read_budget_ms`); without one a read never stops.
    read_budget: Option<Duration>,
    /// #411 A51 (R4): how long the close waits for the writer's answer and its end, the replies of
    /// the deferred appends included (`ledger_observer.close_timeout_ms`); without one it waits as
    /// long as the writer runs.
    close_timeout: Option<Duration>,
    /// #411 A51: the writer's clock in milliseconds, which the read budget and the close bound
    /// are measured on (the failure plan's clock, the process's monotonic clock unless a test
    /// drives its own).
    clock: LedgerMonotonicClock,
    /// LN-5 (#422, LEAN-L §3.3, §3.7): the rows of one page of a history read
    /// (`ledger_observer.history_page_rows`).
    history_page_rows: usize,
    /// #422 LN-WS (R1): the SQLite virtual-machine steps between two looks at the clock of a
    /// read that serves a Runtime request (`ledger_observer.read_check_vm_steps`).
    read_check_vm_steps: u32,
    /// #422 LN-WS (R2): the sequences one history statement of a view page scans at most
    /// (`ledger_observer.history_scan_rows`).
    history_scan_rows: usize,
    /// LN-8 (#422, LEAN-L §3.2 step 2, §3.7): how many of the newest records the formal writer
    /// open authenticates (`ledger_observer.open_verify_tail_records`).
    open_verify_tail_records: usize,
    /// #422 LN-TUNE, tests: counts the rows the store read and authenticated for history reads.
    #[cfg(test)]
    history_rows_read: Option<Arc<std::sync::atomic::AtomicU64>>,
    /// #463 S1-10, tests: counts the writer's reads of every Lab relation.
    #[cfg(test)]
    lab_relations_reads: Option<Arc<std::sync::atomic::AtomicU64>>,
    /// LN-9 (#422, LEAN-L §6): the paced background scrub (the failure plan's) and the database it
    /// reads on its own connection (the formal writer's); the writer has a scrub with both.
    scrub: Option<LedgerScrubPolicy>,
    scrub_database: Option<Arc<actingcommand_runtime_database::RuntimeDatabase>>,
    /// Workflow #468 S2a: what the writer's batches and the run index's background fill share; a
    /// writer with a scrub has it, set by the open.
    run_facts: Option<Arc<sqlite::run_facts::RunFactsShared>>,
    /// Workflow #285 M1: where the writer's usage tally leaves its lines, set anew by the open.
    usage_tally: Arc<sqlite::usage_tally::UsageTallyLines>,
    /// #422 QR-1: the reader threads of the Runtime writer's pool (a writer with a failure plan
    /// and its database), `1..=8`; 2 unless set.
    reader_threads: usize,
    /// #422 RB-1: the deadline of the pool's build of its Lab relations, from its start: the
    /// open's (`ledger_observer.open_timeout_ms`), set by the formal writer open; without one the
    /// pool builds none and its pages read the whole history's relations.
    lab_relations_timeout: Option<Duration>,
}

impl fmt::Debug for GlobalLedgerConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("GlobalLedgerConfig");
        debug
            .field("root", &"<redacted-root>")
            .field("owner_id", &"<redacted-owner-id>");
        #[cfg(test)]
        debug.field("segment_max_bytes", &self.segment_max_bytes);
        debug
            .field("ingress_capacity", &self.ingress_capacity)
            .field("subscription_capacity", &self.subscription_capacity)
            .field("reply_timeout", &self.reply_timeout)
            .field(
                "failure_plan",
                &self.write_failure.as_ref().map(|state| state.plan()),
            )
            .field("capture_policy", &self.capture_policy)
            .field("read_budget", &self.read_budget)
            .field("close_timeout", &self.close_timeout)
            .field("history_page_rows", &self.history_page_rows)
            .field("read_check_vm_steps", &self.read_check_vm_steps)
            .field("history_scan_rows", &self.history_scan_rows)
            .field("open_verify_tail_records", &self.open_verify_tail_records)
            .field("scrub", &self.scrub)
            .field("reader_threads", &self.reader_threads)
            .field("lab_relations_timeout", &self.lab_relations_timeout)
            .finish()
    }
}

impl GlobalLedgerConfig {
    pub fn new(root: impl AsRef<Path>, owner_id: impl Into<String>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            owner_id: owner_id.into(),
            #[cfg(test)]
            segment_max_bytes: DEFAULT_SEGMENT_MAX_BYTES,
            ingress_capacity: DEFAULT_INGRESS_CAPACITY,
            subscription_capacity: DEFAULT_SUBSCRIPTION_CAPACITY,
            reply_timeout: COMMAND_TIMEOUT,
            write_failure: None,
            capture_policy: LedgerCapturePolicy::default(),
            read_budget: None,
            close_timeout: None,
            clock: write_failure::process_clock(),
            history_page_rows: history::DEFAULT_HISTORY_PAGE_ROWS,
            read_check_vm_steps: read_work::DEFAULT_READ_CHECK_VM_STEPS,
            history_scan_rows: history::DEFAULT_HISTORY_SCAN_ROWS,
            open_verify_tail_records: sqlite::DEFAULT_OPEN_VERIFY_TAIL_RECORDS,
            #[cfg(test)]
            history_rows_read: None,
            #[cfg(test)]
            lab_relations_reads: None,
            scrub: None,
            scrub_database: None,
            run_facts: None,
            usage_tally: Arc::default(),
            reader_threads: reader_pool::DEFAULT_READER_THREADS,
            lab_relations_timeout: None,
        }
    }

    /// #422 RB-1: the reader pool builds its Lab relations within `timeout` from the build's
    /// start (the formal writer open's deadline, `ledger_observer.open_timeout_ms`).
    pub(super) fn with_lab_relations_timeout(mut self, timeout: Duration) -> Self {
        self.lab_relations_timeout = Some(timeout);
        self
    }

    /// #422 QR-1: the reader threads of the Runtime writer's pool, `1..=8`; any other number is
    /// `invalid_ledger_config` at the open.
    pub fn with_reader_threads(mut self, threads: usize) -> Self {
        self.reader_threads = threads;
        self
    }

    /// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9): the running Runtime's writer. A
    /// failed write is read back and tried again by `plan`'s policy; when the attempts are used
    /// up, or the store reports an integrity or format failure, the writer writes its dump and
    /// `plan`'s sink stops the Runtime; the open imports a dump an earlier run left. Without a
    /// plan (an offline writer, §6) a failed write is not tried again and ends the writer.
    /// #411 A51: the plan also carries the read budget, the close bound and the clock both are
    /// measured on.
    pub fn with_failure_plan(mut self, plan: LedgerFailurePlan) -> Self {
        // Workflow #383 AO-2: the plan carries the capture queue's policy too.
        self.capture_policy = plan.capture_policy().clone();
        self.read_budget = plan.read_budget().or(self.read_budget);
        self.close_timeout = plan.close_timeout().or(self.close_timeout);
        self.history_page_rows = plan.history_page_rows().unwrap_or(self.history_page_rows);
        // #422 LN-WS: the in-statement bound of a request's read and the span of a history
        // statement.
        self.read_check_vm_steps = plan
            .read_check_vm_steps()
            .unwrap_or(self.read_check_vm_steps);
        self.history_scan_rows = plan.history_scan_rows().unwrap_or(self.history_scan_rows);
        self.open_verify_tail_records = plan
            .open_verify_tail_records()
            .unwrap_or(self.open_verify_tail_records);
        // LN-9 (#422): and the writer's scrub.
        self.scrub = plan.scrub().cloned();
        // #422 QR-1 fix 1, tests: a reader pool of another size.
        #[cfg(test)]
        if let Some(threads) = plan.reader_threads_for_test() {
            self.reader_threads = threads;
        }
        // #422 RB-1, tests: the pool builds no Lab relations, or builds them within another
        // deadline.
        #[cfg(test)]
        if let Some(timeout) = plan.lab_relations_timeout_for_test() {
            self.lab_relations_timeout = timeout;
        }
        self.clock = plan.clock();
        if let Some(timeout) = plan.reply_timeout() {
            self.reply_timeout = timeout;
        }
        self.write_failure = Some(write_failure::WriteFailureState::new(plan));
        self
    }

    /// #411 A51 (R2): the work budget of one read on the writer thread; it must be below the
    /// reply limit.
    pub fn with_read_budget(mut self, budget: Duration) -> Self {
        self.read_budget = Some(budget);
        self
    }

    /// #411 A51 (R4): how long the close waits for the writer; it must be above the read
    /// budget.
    pub fn with_close_timeout(mut self, timeout: Duration) -> Self {
        self.close_timeout = Some(timeout);
        self
    }

    /// #411 A51: the writer's clock in milliseconds (a test drives its own).
    pub fn with_clock(mut self, clock: LedgerMonotonicClock) -> Self {
        self.clock = clock;
        self
    }

    /// LN-5 (#422, LEAN-L §3.7): the rows of one page of a history read, `1..=4096`
    /// (`ledger_observer.history_page_rows`; 256 unless set).
    pub fn with_history_page_rows(mut self, rows: usize) -> Self {
        self.history_page_rows = rows;
        self
    }

    /// #422 LN-WS (R1): the SQLite virtual-machine steps between two looks at the clock of a
    /// read that serves a Runtime request (`ledger_observer.read_check_vm_steps`; 10 000 unless
    /// set).
    pub fn with_read_check_vm_steps(mut self, steps: u32) -> Self {
        self.read_check_vm_steps = steps;
        self
    }

    /// #422 LN-WS (R2): the sequences one history statement of a view page scans at most
    /// (`ledger_observer.history_scan_rows`; 65 536 unless set).
    pub fn with_history_scan_rows(mut self, rows: usize) -> Self {
        self.history_scan_rows = rows;
        self
    }

    /// LN-8 (#422, LEAN-L §3.7): how many of the newest records the formal writer open
    /// authenticates, `1..=1000000` (`ledger_observer.open_verify_tail_records`; 4096 unless
    /// set).
    pub fn with_open_verify_tail_records(mut self, records: usize) -> Self {
        self.open_verify_tail_records = records;
        self
    }

    /// LN-9 (#422, LEAN-L §6): the database the writer's scrub reads on its own connection (the
    /// formal writer's, `LedgerMaintenance::open_writer_timed`).
    pub(super) fn with_scrub_database(
        mut self,
        database: Arc<actingcommand_runtime_database::RuntimeDatabase>,
    ) -> Self {
        self.scrub_database = Some(database);
        self
    }

    /// #422 LN-TUNE, tests: `counter` counts the rows the store reads and authenticates for
    /// the writer's history reads.
    #[cfg(test)]
    pub(crate) fn with_history_rows_read(
        mut self,
        counter: Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        self.history_rows_read = Some(counter);
        self
    }

    /// #463 S1-10, tests: `counter` counts the writer's reads of every Lab relation, the read an
    /// append's Lab relation makes when no Lab anchor names its record's request or correlation.
    #[cfg(test)]
    pub(crate) fn with_lab_relations_reads(
        mut self,
        counter: Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        self.lab_relations_reads = Some(counter);
        self
    }

    /// Workflow #383 AO-1: how long a caller waits for one writer reply
    /// ([`GlobalLedger::REPLY_TIMEOUT`] unless set; the Runtime sets
    /// `ledger_observer.writer_reply_timeout_ms` through its failure plan, #422 LN-TUNE); a wait
    /// that runs out is the error `writer_response_timeout`.
    pub fn with_reply_timeout(mut self, timeout: Duration) -> Self {
        self.reply_timeout = timeout;
        self
    }

    #[cfg(test)]
    pub fn with_segment_max_bytes(mut self, bytes: u64) -> Self {
        self.segment_max_bytes = bytes;
        self
    }

    pub fn with_ingress_capacity(mut self, capacity: usize) -> Self {
        self.ingress_capacity = capacity;
        self
    }

    pub fn with_subscription_capacity(mut self, capacity: usize) -> Self {
        self.subscription_capacity = capacity;
        self
    }

    fn validate(&self) -> GlobalLedgerResult<()> {
        if self.root.as_os_str().is_empty() {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ValidateRoot.location(),
            ));
        }
        if !is_identifier(&self.owner_id) {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ValidateOwnerId.location(),
            ));
        }
        #[cfg(test)]
        if self.segment_max_bytes < 128 {
            return Err(GlobalLedgerError::fatal_untyped(
                LedgerCode::InvalidLedgerConfig.as_str(),
                "validate_segment_size",
            ));
        }
        if self.ingress_capacity == 0 {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ValidateIngressCapacity.location(),
            ));
        }
        if self.reply_timeout.is_zero() {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ConfigureLedgerWritePolicy.location(),
            ));
        }
        if self.subscription_capacity == 0 {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ValidateSubscriptionCapacity.location(),
            ));
        }
        // LN-5: a history page holds at least one row and at most the key's bound; LN-8: so does
        // the open's tail.
        if !(1..=history::MAX_HISTORY_PAGE_ROWS).contains(&self.history_page_rows)
            || !(1..=sqlite::MAX_OPEN_VERIFY_TAIL_RECORDS).contains(&self.open_verify_tail_records)
        {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ConfigureLedgerWritePolicy.location(),
            ));
        }
        // #422 LN-WS: a request's read looks at its clock at least every million SQLite steps,
        // and a history statement spans one sequence at least. #422 QR-1: a reader pool has one
        // reader at least and eight at most.
        if !(1..=read_work::MAX_READ_CHECK_VM_STEPS).contains(&self.read_check_vm_steps)
            || !(1..=history::MAX_HISTORY_SCAN_ROWS).contains(&self.history_scan_rows)
            || !(1..=reader_pool::MAX_READER_THREADS).contains(&self.reader_threads)
        {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ConfigureLedgerWritePolicy.location(),
            ));
        }
        // #411 A51: a read stops before a caller stops waiting for it, and the close waits
        // longer than one read.
        if self
            .read_budget
            .is_some_and(|budget| budget.is_zero() || budget >= self.reply_timeout)
            || self.close_timeout.is_some_and(|timeout| {
                timeout.is_zero() || self.read_budget.is_some_and(|budget| timeout <= budget)
            })
        {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                LedgerLocation::ConfigureLedgerWritePolicy.location(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubscriptionOptions {
    replay_page_events: usize,
}

impl SubscriptionOptions {
    pub fn new(replay_page_events: usize) -> GlobalLedgerResult<Self> {
        if !(1..=MAX_REPLAY_PAGE_EVENTS).contains(&replay_page_events) {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidReplayPageSize.code(),
                LedgerLocation::ConfigureSubscription.location(),
            ));
        }
        Ok(Self { replay_page_events })
    }
}

impl Default for SubscriptionOptions {
    fn default() -> Self {
        Self {
            replay_page_events: DEFAULT_REPLAY_PAGE_EVENTS,
        }
    }
}

#[derive(Clone)]
pub struct Sha256SecretFingerprinter {
    private_salt: Vec<u8>,
}

impl fmt::Debug for Sha256SecretFingerprinter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Sha256SecretFingerprinter")
            .field("private_salt", &"<redacted>")
            .finish()
    }
}

impl Sha256SecretFingerprinter {
    pub fn new(salt: impl AsRef<[u8]>) -> GlobalLedgerResult<Self> {
        let salt = salt.as_ref();
        if salt.is_empty() {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidRedactorConfig.code(),
                LedgerLocation::ConfigureRedactor.location(),
            ));
        }
        Ok(Self {
            private_salt: salt.to_vec(),
        })
    }
}

impl SecretFingerprinter for Sha256SecretFingerprinter {
    fn fingerprint(
        &self,
        field: SecretField,
        original: &str,
    ) -> Result<Sha256Fingerprint, SanitizationError> {
        if self.private_salt.is_empty() {
            return Err(SanitizationError::fingerprinter_failure());
        }
        let mut digest = Sha256::new();
        digest.update(&self.private_salt);
        digest.update([0]);
        digest.update(match field {
            SecretField::AccountIdentity => b"account_identity".as_slice(),
            SecretField::AuthenticationMaterial => b"authentication_material".as_slice(),
            // Workflow #398 RD-1b (model-398 v1.1 §3.4): a handset's serial.
            SecretField::DeviceSerial => b"device_serial".as_slice(),
        });
        digest.update([0]);
        digest.update(original.as_bytes());
        Sha256Fingerprint::new(format!("sha256:{:x}", digest.finalize()), original)
    }
}

/// Workflow #485 START-1 (`contracts/ledger-store.md`, "The runs of a range"): one run with a link
/// row in a range of sequences, and the sequence of its first such row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerRunStart {
    pub run_id: actingcommand_contract::RunId,
    pub first_sequence: u64,
}

/// The writer's answer to one span of [`GlobalLedger::run_starts_between`]: the runs with a link
/// row in the span, each with its first one there, and the sequence the span ends at.
type RunStartsReply = GlobalLedgerResult<(Vec<LedgerRunStart>, u64)>;

/// The writer's answer to a view page read: the page and the read's observation.
type ProjectViewReply = (
    GlobalLedgerResult<RuntimeEventQueryPage>,
    Option<LedgerProjectViewObservation>,
);

enum WriterCommand {
    ReconcilePriorEpochCloses {
        writer: actingcommand_contract::OwnerEpoch,
        journal: Arc<crate::owner_journal::RuntimeOwnerJournal>,
        after: Option<actingcommand_contract::PriorEpochScope>,
        deadline: Instant,
        response: SyncSender<GlobalLedgerResult<Option<actingcommand_contract::PriorEpochScope>>>,
    },
    ReleaseLabPin {
        target: actingcommand_contract::LabPinReleaseTarget,
        request: actingcommand_contract::TerminalEvent,
        response: SyncSender<GlobalLedgerResult<actingcommand_contract::LabPinReleaseResult>>,
    },
    ResolveArtifact {
        selection: Box<LedgerArtifactSelection>,
        deadline: Instant,
        response: SyncSender<GlobalLedgerResult<ResolvedLedgerArtifact>>,
    },
    RetentionCandidates {
        after: Option<actingcommand_contract::ArtifactId>,
        response: SyncSender<GlobalLedgerResult<ArtifactRetentionCandidates>>,
    },
    /// #422 LN-7c Q (final-query §2): at a frame cleaner pass start, the writer keeps of the
    /// capture frame objects only those of the frames present in the live frame store. Its writer
    /// command kind is `RetentionCandidates`, the cleaner's retention command, so task timing
    /// records keep their closed set of command kinds. #422 QR-1: one bounded chunk of it.
    RetainLiveFrames {
        live: Arc<std::collections::BTreeSet<actingcommand_contract::ArtifactId>>,
        cursor: Option<LiveFramesCursor>,
        max_objects: usize,
        response: SyncSender<GlobalLedgerResult<LiveFramesChunk>>,
    },
    AdmitArtifactEviction {
        guard: Box<actingcommand_artifact_store::ArtifactDeleteGuard>,
        response: SyncSender<GlobalLedgerResult<ArtifactEvictionAdmission>>,
    },
    FinishArtifactEviction {
        permit: Box<ArtifactEvictionPermit>,
        disposition: actingcommand_contract::ArtifactEvictionDisposition,
        outcome: Option<actingcommand_contract::outcome::Outcome>,
        response: SyncSender<GlobalLedgerResult<PersistedEvent>>,
    },
    /// Workflow #383 AO-2: records wait in the capture queue (a wake token; no reply).
    Flush,
    /// Workflow #383 AO-2 (§8.4): the flush barrier's read of a finished record's sequence;
    /// `None` when the record was refused and not written.
    CommittedSequence {
        event_id: EventId,
        response: SyncSender<GlobalLedgerResult<Option<u64>>>,
    },
    ReconcileScheduledPolicySettlement {
        execution: Box<PolicyExecutionEventData>,
        /// Incident 12-27: the sequence of the decision's dispatch intent, from which its records
        /// are read; the whole history without it.
        intent_sequence: Option<u64>,
        response: SyncSender<GlobalLedgerResult<PersistedEvent>>,
    },
    Query {
        query: EventQuery,
        response: SyncSender<GlobalLedgerResult<Vec<PersistedEvent>>>,
    },
    QueryPage {
        query: EventQuery,
        after_sequence: u64,
        through_sequence: u64,
        page_events: usize,
        response: SyncSender<GlobalLedgerResult<Vec<PersistedEvent>>>,
    },
    /// Workflow #422 LN-2: the tagged state under the key prefixes. Its writer command kind is
    /// `Query`, so task timing records keep their closed set of command kinds.
    TaggedState {
        prefixes: Vec<String>,
        response: SyncSender<GlobalLedgerResult<LedgerTaggedState>>,
    },
    /// #422 LN-7c C: whether the capture frame or the run an evidence read confirmation names is
    /// in the ledger. Its writer command kind is `Query`, so task timing records keep their
    /// closed set of command kinds.
    EvidenceTarget {
        target: LedgerEvidenceTarget,
        response: SyncSender<GlobalLedgerResult<bool>>,
    },
    /// #419 LN-WS-F (R2): the records through `through_sequence` that carry one of `artifacts`,
    /// by the `artifact_id` index. Its writer command kind is `Query`, so task timing records
    /// keep their closed set of command kinds.
    ArtifactRecords {
        artifacts: std::collections::BTreeSet<actingcommand_contract::ArtifactId>,
        through_sequence: u64,
        response: SyncSender<GlobalLedgerResult<Vec<PersistedEvent>>>,
    },
    /// Workflow #485 START-1: the runs with a link row in one span of
    /// `ledger_observer.history_scan_rows` sequences after `after` (through `through` at most),
    /// read from the link rows alone. Its writer command kind is `Query`, so task timing records
    /// keep their closed set of command kinds.
    RunStarts {
        after: u64,
        through: u64,
        response: SyncSender<RunStartsReply>,
    },
    ProjectViewPage {
        query: EventQuery,
        profile: ProjectionProfile,
        request: RuntimeEventQueryPageRequest,
        /// #411 A51: the page with the read's observation, which tests read.
        response: SyncSender<ProjectViewReply>,
    },
    ProjectSchedulingOutcomes {
        expected: Box<SchedulingOutcomeIdentity>,
        through_sequence: u64,
        response: SyncSender<GlobalLedgerResult<SchedulingOutcomeProjection>>,
    },
    LatestSequence {
        response: SyncSender<GlobalLedgerResult<u64>>,
    },
    /// Workflow #422 LN-4 (`contracts/ledger-observer.md` §11.5): the index rows of `role` whose key
    /// starts with one of `prefixes`; no record is read.
    IndexList {
        role: LedgerIndexRole,
        prefixes: Vec<String>,
        response: SyncSender<GlobalLedgerResult<index_read::LedgerIndexList>>,
    },
    /// Workflow #422 LN-4 (§11.5): the checked records of `rows`, some of the rows of `role` an
    /// [`Self::IndexList`] answered (`index_read::INDEX_BATCH_ROWS` at most).
    IndexRecords {
        role: LedgerIndexRole,
        rows: Vec<index_read::StoredIndexRow>,
        response: SyncSender<GlobalLedgerResult<Vec<LedgerIndexRecord>>>,
    },
    Subscribe {
        cursor: SubscriptionCursor,
        response: SyncSender<GlobalLedgerResult<SubscriptionRegistration>>,
    },
    ReplayPage {
        after_sequence: u64,
        through_sequence: u64,
        page_events: usize,
        response: SyncSender<GlobalLedgerResult<ReplayedPage>>,
    },
    Project {
        query: EventQuery,
        profile: ProjectionProfile,
        response: SyncSender<GlobalLedgerResult<Vec<ProjectedEvent>>>,
    },
    ProjectPage {
        query: EventQuery,
        profile: ProjectionProfile,
        after_sequence: u64,
        through_sequence: u64,
        page_events: usize,
        response: SyncSender<GlobalLedgerResult<Vec<ProjectedEvent>>>,
    },
    Shutdown {
        response: SyncSender<GlobalLedgerResult<()>>,
    },
    #[cfg(test)]
    TestTerminalFailure { error: GlobalLedgerError },
    #[cfg(test)]
    TestSubscriberCount { response: SyncSender<usize> },
    /// #422 QR-1, tests: the writer holds `count` new capture frame objects, as if records had
    /// named them; their ids come back.
    #[cfg(test)]
    TestSeedFrameObjects {
        count: usize,
        response: SyncSender<Vec<actingcommand_contract::ArtifactId>>,
    },
}

/// One deferred append whose writer reply has not been awaited yet.
struct PendingReply {
    receiver: Receiver<LedgerAppendOutcome>,
    event_type: EventType,
    enqueued_at: Instant,
}

/// Acceptance ticket of a deferred append. Acceptance is not commit: the event id was
/// issued before the fact reached the store, so nothing may link to it or treat the fact
/// as persisted until `confirm_deferred` reports it committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredAppend {
    ticket: usize,
    event_id: EventId,
}

impl DeferredAppend {
    /// Position in the pending queue at acceptance; meaningful only until the next confirmation.
    pub const fn ticket(&self) -> usize {
        self.ticket
    }

    /// The draft's runtime-issued id; it is not a committed reference before confirmation.
    pub const fn event_id(&self) -> &EventId {
        &self.event_id
    }
}

/// Reference to a fact whose commit an actual writer reply confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistedEventRef {
    event_id: EventId,
    sequence: u64,
    event_type: EventType,
}

impl PersistedEventRef {
    fn from_event(event: &PersistedEvent) -> Self {
        Self {
            event_id: *event.event_id(),
            sequence: event.sequence(),
            event_type: event.event_type(),
        }
    }

    pub const fn event_id(&self) -> &EventId {
        &self.event_id
    }

    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    pub const fn event_type(&self) -> EventType {
        self.event_type
    }
}

/// Outcome of one confirmation boundary. `failed` holds the writer's replies verbatim;
/// `pending` counts replies that had not arrived by the deadline.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DeferredSummary {
    pub committed: Vec<PersistedEventRef>,
    pub failed: Vec<GlobalLedgerError>,
    pub pending: usize,
}

impl DeferredSummary {
    fn record(&mut self, result: GlobalLedgerResult<PersistedEvent>) {
        match result {
            Ok(event) => self.committed.push(PersistedEventRef::from_event(&event)),
            Err(error) => self.failed.push(error),
        }
    }
}

pub struct GlobalLedger {
    /// LN-5 (#422): the rows of one page of a history read (`history_page_rows`).
    history_page_rows: usize,
    sender: Option<SyncSender<WriterCommand>>,
    writer: Option<JoinHandle<GlobalLedgerResult<()>>>,
    commit_statistics: Arc<CommitStatistics>,
    // Replies of accepted-but-unconfirmed appends, oldest first.
    deferred: Mutex<Vec<PendingReply>>,
    /// Workflow #383 AO-1: how long a caller waits for the reply to a read; a write of the
    /// Runtime's writer is waited for until it ends ([`Self::receive_written`]).
    reply_timeout: Duration,
    /// Incident 12-27: the live [`ReplyLimitWaiver`]s; while there is one, a read waits as a
    /// write does. Those of one thread alone are `waived_threads`'s.
    reply_limit_waivers: Arc<std::sync::atomic::AtomicUsize>,
    /// Incident 12-27: the threads whose own reads have no reply limit now.
    waived_threads: WaivedThreads,
    /// Workflow #383 AO-1 (`contracts/ledger-observer.md` §14 T8): the probe that stops a
    /// stalled write attempt; only a writer with a failure plan has one.
    probe: Option<WriteProbe>,
    /// Workflow #383 AO-2 (§7): the capture queue every write passes.
    queue: Arc<capture::CaptureQueue>,
    /// Workflow #383 AO-2 (§7): the spill thread; only a writer with a failure plan spills.
    spill: Option<capture::SpillThread>,
    /// #411 A51 (R4): how long the close waits for the writer, on `clock`.
    close_timeout: Option<Duration>,
    clock: LedgerMonotonicClock,
    /// #411 A51 (R4): what the writer is doing now, for a close that waits too long.
    writer_work: Arc<WriterWork>,
    /// LN-9 (#422, LEAN-L §6): the paced background scrub; only the Runtime's writer has one.
    scrub: Option<sqlite::scrub::ScrubThread>,
    /// Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): the run index's background fill,
    /// at the scrub's pace; a writer with a scrub has one.
    run_facts: Option<sqlite::run_facts::RunFactsThread>,
    /// Workflow #285 M1 (`contracts/ledger-observer.md` §11.10): what the writer said about its
    /// usage tally and nobody took yet.
    usage_tally: Arc<sqlite::usage_tally::UsageTallyLines>,
    /// Since 0.12.193 (`contracts/ledger-observer.md` §15): the background copy of the write-ahead
    /// log into the database file, which this writer's commits then do not make; a writer whose
    /// scrub policy names it has one.
    wal: Option<sqlite::wal_checkpoint::WalCheckpointThread>,
    /// The scrub warnings and log copy reports nobody took before the close, for
    /// [`Self::close_reporting`].
    closing_reports: Vec<LedgerStorageReport>,
    /// #422 LN-7c Q: the database the frame cleaner's queries read on their own connection (a
    /// formal writer's), and how often a query looks at its stop inside a statement
    /// (`ledger_observer.read_check_vm_steps`). Since 0.12.205 also the one whose size
    /// [`Self::database_usage`] reads.
    frame_query_database: Option<Arc<actingcommand_runtime_database::RuntimeDatabase>>,
    read_check_vm_steps: u32,
    /// #422 QR-1: the reader pool that reads the view pages (#422 RA-1: and resolves the
    /// artifacts) off the writer thread; only the Runtime's writer (a failure plan and its
    /// database) has one.
    reader_pool: Option<reader_pool::ReaderPool>,
    /// #422 QR-1: why the Runtime's writer has no reader pool (its connections did not open);
    /// the writer reads the pages then, and the Runtime says so as a warning.
    reader_pool_finding: Option<GlobalLedgerError>,
    /// #422 W1-8 (P30): the committed points the writer publishes after every commit, read by
    /// [`Self::published_head`] without a writer command; `None` for a writer that publishes
    /// none (no failure plan), whatever became of its reader pool.
    read_points: Option<Arc<reader_pool::ReadPoints>>,
}

/// Incident 12-27 (`contracts/ledger-observer.md` §9.1): while it lives, the reads of its ledger
/// have no reply limit ([`GlobalLedger::waive_reply_limit`]). It holds no borrow of the ledger, so
/// one waiver covers a start, which hands the ledger on.
#[must_use = "the reply limit is back once the waiver is dropped"]
pub struct ReplyLimitWaiver {
    waivers: Arc<std::sync::atomic::AtomicUsize>,
}

impl Drop for ReplyLimitWaiver {
    fn drop(&mut self) {
        self.waivers
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// Incident 12-27: the threads whose reads of the ledger that owns this list have no reply limit,
/// one entry for each [`ThreadReplyLimitWaiver`] a thread holds. The lock is taken in these three
/// functions alone, and under it only the list is touched: nobody takes another lock while holding
/// it.
#[derive(Default)]
struct WaivedThreads {
    threads: Mutex<Vec<ThreadId>>,
}

impl WaivedThreads {
    fn add(&self, thread: ThreadId) {
        self.threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(thread);
    }

    /// Takes one entry of `thread` out; its others stay.
    fn remove(&self, thread: ThreadId) {
        let mut threads = self.threads.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = threads.iter().rposition(|waived| *waived == thread) {
            threads.remove(entry);
        }
    }

    fn contains(&self, thread: ThreadId) -> bool {
        self.threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&thread)
    }
}

/// Incident 12-27 (`contracts/ledger-observer.md` §9.1): while it lives, the reads of its ledger
/// that the thread which took it sends have no reply limit
/// ([`GlobalLedger::waive_reply_limit_on_this_thread`]); every other thread's keep theirs. It stays
/// on its thread.
#[must_use = "the reply limit is back once the waiver is dropped"]
pub struct ThreadReplyLimitWaiver<'a> {
    ledger: &'a GlobalLedger,
    // Not `Send`: it is dropped on the thread whose entry it is.
    on_this_thread: std::marker::PhantomData<*const ()>,
}

impl Drop for ThreadReplyLimitWaiver<'_> {
    fn drop(&mut self) {
        self.ledger.waived_threads.remove(thread::current().id());
    }
}

/// #411 A51 (R4): the operation of the writer's command in progress (or of its flush) and when
/// it began on the writer's clock; empty between commands. Incident 12-27
/// (`contracts/ledger-observer.md` §9.1): the writer keeps it itself, so the probe reads from it
/// what the writer has in hand, whoever waits and however long.
#[derive(Default)]
struct WriterWork {
    current: Mutex<Option<(Location, u64)>>,
}

impl WriterWork {
    fn enter(&self, operation: Location, started_ms: u64) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((operation, started_ms));
    }

    fn leave(&self) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The operation in progress and how long it has run at `now_ms`.
    fn at(&self, now_ms: u64) -> Option<(Location, u64)> {
        let current = *self.current.lock().unwrap_or_else(PoisonError::into_inner);
        current.map(|(operation, started_ms)| (operation, now_ms.saturating_sub(started_ms)))
    }

    /// Incident 12-27: `judge`'s answer on what the writer has in hand, its operation and when it
    /// began. The writer enters and leaves nothing until `judge` answered, so the judged thing is
    /// still in its hand.
    fn judged<T>(&self, judge: impl FnOnce(Option<(Location, u64)>) -> T) -> T {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        judge(*current)
    }
}

/// #411 A51: what the writer thread works with besides its store and queues: its clock, the
/// read budget and where it says what it is doing.
struct WriterContext {
    clock: LedgerMonotonicClock,
    read_budget: Option<Duration>,
    /// #422 LN-WS (R1): how often a request's read looks at the clock inside its statements
    /// (`ledger_observer.read_check_vm_steps`).
    read_check_vm_steps: u32,
    /// Since 0.12.206: who hears that a start's load of the tagged state is past the read budget.
    read_overrun_report: Option<LedgerReadOverrunReport>,
    work: Arc<WriterWork>,
    /// #422 QR-1: where the writer publishes its committed point for the reader pool, after
    /// every commit and before the commit's replies; `None` for a writer without a pool.
    points: Option<Arc<reader_pool::ReadPoints>>,
}

impl WriterContext {
    /// Incident 12-27: the writer begins `operation` now.
    fn enter(&self, operation: LedgerLocation) {
        self.work.enter(operation.location(), (self.clock)());
    }

    /// #422 QR-1: publishes `store`'s committed point for the reader pool.
    fn publish<S: LedgerStore>(&self, store: &S) {
        if let Some(points) = &self.points {
            points.publish(store);
        }
    }
}

/// Workflow #383 AO-1 (§14 T8): the probe thread and the flag that ends it.
struct WriteProbe {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: JoinHandle<()>,
}

impl WriteProbe {
    /// The probe holds the queue weakly: once the writer has ended, the queue is closed and
    /// every later command fails at once as `writer_unavailable`.
    fn start(
        state: Arc<write_failure::WriteFailureState>,
        receiver: Weak<Mutex<Receiver<WriterCommand>>>,
        queue: Arc<capture::CaptureQueue>,
        work: Arc<WriterWork>,
    ) -> GlobalLedgerResult<Self> {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let probe_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("actingcommand-ledger-probe".to_string())
            .spawn(move || probe_loop(&state, &receiver, &queue, &work, &probe_stop))
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::WriterSpawnFailed.code(),
                    LedgerLocation::LedgerAttemptWatch.location(),
                    &error,
                )
            })?;
        Ok(Self { stop, thread })
    }

    /// Tells the probe to look no more.
    fn stop(&self) {
        let (stopped, changed) = &*self.stop;
        *stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        changed.notify_all();
    }

    fn finish(self) -> GlobalLedgerResult<()> {
        self.stop();
        self.thread.join().map_err(|_| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterPanicked.code(),
                LedgerLocation::LedgerAttemptWatch.location(),
            )
        })
    }
}

/// Workflow #383 AO-1 (§9.1, §14 T8): every `health_probe_interval_ms` the probe looks at the
/// write attempt in progress; one that started more than `flush_attempt_stall_ms` ago is treated
/// as exhausted: the probe seals the writer and runs §9.2 itself, the records in flight included
/// (AO-2: through the capture queue, which holds the batch in flight).
///
/// Incident 12-27: with no attempt in progress it judges what else the writer has in hand (`work`:
/// a read, a wait for the shared connection or for the spill thread) by the same limit, from when
/// it began or last moved ([`write_failure::WriteFailureState::moved`]). A writer stuck there
/// writes nothing either, and every append waits behind it. The verdict is said at once
/// (`LedgerFailureSink::stalled`), since the dump after it can wait for what holds the writer. A
/// writer that ended has nothing in hand, whatever it was doing.
fn probe_loop(
    state: &write_failure::WriteFailureState,
    receiver: &Weak<Mutex<Receiver<WriterCommand>>>,
    queue: &capture::CaptureQueue,
    work: &WriterWork,
    stop: &(Mutex<bool>, Condvar),
) {
    let interval = Duration::from_millis(state.plan().policy().health_probe_interval_ms());
    let (stopped, changed) = stop;
    let mut guard = stopped.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        guard = changed
            .wait_timeout_while(guard, interval, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
        if *guard {
            return;
        }
        let judged = work.judged(|in_hand| {
            state.seal_if_stalled(in_hand.filter(|_| receiver.strong_count() > 0))
        });
        if let Some((held, stalled)) = judged {
            drop(guard);
            state.report_stalled(&stalled);
            // The stalled writer still holds the queue, so it is there to answer.
            if let Some(receiver) = receiver.upgrade() {
                refuse_queued(&receiver, &write_failure::sealed_error());
            }
            queue.seal_and_dump(held, Vec::new(), &stalled, false);
            return;
        }
    }
}

/// §9.2: the commands still queued when the writer is sealed; each is answered with `error`.
/// Workflow #383 AO-2: appends wait in the capture queue, which the seal dumps.
fn refuse_queued(receiver: &Mutex<Receiver<WriterCommand>>, error: &GlobalLedgerError) {
    let receiver = receiver.lock().unwrap_or_else(PoisonError::into_inner);
    while let Ok(command) = receiver.try_recv() {
        refuse_command(command, error);
    }
}

/// Answers one queued command with `error`.
fn refuse_command(command: WriterCommand, error: &GlobalLedgerError) {
    let refused = error.clone();
    match command {
        WriterCommand::Flush => {}
        WriterCommand::CommittedSequence { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ReconcilePriorEpochCloses { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ReleaseLabPin { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ResolveArtifact { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::RetentionCandidates { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::RetainLiveFrames { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::AdmitArtifactEviction { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::FinishArtifactEviction { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ReconcileScheduledPolicySettlement { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::Query { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::QueryPage { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::TaggedState { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::EvidenceTarget { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ArtifactRecords { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::RunStarts { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ProjectViewPage { response, .. } => {
            let _ = response.send((Err(refused), None));
        }
        WriterCommand::ProjectSchedulingOutcomes { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::LatestSequence { response } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::IndexList { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::IndexRecords { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::Subscribe { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ReplayPage { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::Project { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::ProjectPage { response, .. } => {
            let _ = response.send(Err(refused));
        }
        WriterCommand::Shutdown { response } => {
            let _ = response.send(Err(refused));
        }
        #[cfg(test)]
        WriterCommand::TestTerminalFailure { .. }
        | WriterCommand::TestSubscriberCount { .. }
        | WriterCommand::TestSeedFrameObjects { .. } => {}
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalLedgerCommitSnapshot {
    pub writer_id: CorrelationId,
    pub sampled_at_monotonic_ns: u64,
    pub successful_commits: u64,
    pub through_sequence: u64,
    pub write_sync_total_ns: u64,
    pub write_sync_max_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalLedgerCommitObservation {
    Available(GlobalLedgerCommitSnapshot),
    Unavailable(PerformanceLedgerUnavailable),
}

#[derive(Clone, Copy)]
struct CommitTotals {
    successful_commits: u64,
    through_sequence: u64,
    write_sync_total_ns: u64,
    write_sync_max_ns: u64,
}

struct CommitStatistics {
    writer_id: CorrelationId,
    started: Instant,
    totals: Mutex<Option<CommitTotals>>,
    writer_peak: Mutex<LedgerWriterPeak>,
}

impl CommitStatistics {
    fn new(through_sequence: u64) -> GlobalLedgerResult<Self> {
        let issuer = IdentifierIssuer::new().map_err(|_| {
            GlobalLedgerError::fatal(
                LedgerCode::LedgerStatisticsIdentityFailed.code(),
                LedgerLocation::StartCommitStatistics.location(),
            )
        })?;
        let writer_id = *issuer
            .mint_correlation_id()
            .map_err(|_| {
                GlobalLedgerError::fatal(
                    LedgerCode::LedgerStatisticsIdentityFailed.code(),
                    LedgerLocation::StartCommitStatistics.location(),
                )
            })?
            .transport();
        Ok(Self {
            writer_id,
            started: Instant::now(),
            totals: Mutex::new(Some(CommitTotals {
                successful_commits: 0,
                through_sequence,
                write_sync_total_ns: 0,
                write_sync_max_ns: 0,
            })),
            writer_peak: Mutex::new(LedgerWriterPeak::default()),
        })
    }

    /// Records one finished writer command in the open peak window. The guard only assigns
    /// plain fields, so a poisoned lock still holds a whole value and is used as is.
    fn record_writer_command(
        &self,
        command: LedgerWriterCommandKind,
        elapsed: Duration,
        whole_ledger_query: bool,
    ) {
        let mut peak = self
            .writer_peak
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        peak.commands = peak.commands.saturating_add(1);
        if peak.longest.is_none_or(|(_, longest)| elapsed > longest) {
            peak.longest = Some((command, elapsed));
        }
        if whole_ledger_query {
            peak.whole_ledger_queries = peak.whole_ledger_queries.saturating_add(1);
        }
    }

    /// Since 0.12.206: how many events a read hands its caller, recorded in the open peak window
    /// before the caller has them, so a window its caller closes then holds that read.
    fn record_read(&self, read_events: usize) {
        let mut peak = self
            .writer_peak
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        peak.largest_read_events = peak
            .largest_read_events
            .max(u64::try_from(read_events).unwrap_or(u64::MAX));
    }

    fn take_writer_peak(&self) -> LedgerWriterPeak {
        std::mem::take(
            &mut *self
                .writer_peak
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// The statistics lock is acquired only after file I/O has completed.
    fn record_success(&self, sequence: u64, elapsed_ns: Option<u64>) -> GlobalLedgerResult<()> {
        let mut totals = self.totals.lock().map_err(|_| {
            GlobalLedgerError::fatal(
                LedgerCode::LedgerStatisticsPoisoned.code(),
                LedgerLocation::RecordCommitStatistics.location(),
            )
        })?;
        *totals = totals.and_then(|previous| {
            let elapsed = elapsed_ns?;
            if previous.through_sequence.checked_add(1) != Some(sequence) {
                return None;
            }
            Some(CommitTotals {
                successful_commits: previous.successful_commits.checked_add(1)?,
                through_sequence: sequence,
                write_sync_total_ns: previous.write_sync_total_ns.checked_add(elapsed)?,
                write_sync_max_ns: previous.write_sync_max_ns.max(elapsed),
            })
        });
        Ok(())
    }

    fn sample(&self) -> GlobalLedgerResult<GlobalLedgerCommitObservation> {
        let totals = match self.totals.try_lock() {
            Ok(totals) => totals,
            Err(TryLockError::WouldBlock) => {
                return Ok(GlobalLedgerCommitObservation::Unavailable(
                    PerformanceLedgerUnavailable::Busy,
                ));
            }
            Err(TryLockError::Poisoned(_)) => {
                return Err(GlobalLedgerError::fatal(
                    LedgerCode::LedgerStatisticsPoisoned.code(),
                    LedgerLocation::SampleCommitStatistics.location(),
                ));
            }
        };
        let elapsed = Instant::now()
            .checked_duration_since(self.started)
            .and_then(|value| u64::try_from(value.as_nanos()).ok());
        let (Some(totals), Some(sampled_at_monotonic_ns)) = (*totals, elapsed) else {
            return Ok(GlobalLedgerCommitObservation::Unavailable(
                PerformanceLedgerUnavailable::CounterOverflow,
            ));
        };
        Ok(GlobalLedgerCommitObservation::Available(
            GlobalLedgerCommitSnapshot {
                writer_id: self.writer_id,
                sampled_at_monotonic_ns,
                successful_commits: totals.successful_commits,
                through_sequence: totals.through_sequence,
                write_sync_total_ns: totals.write_sync_total_ns,
                write_sync_max_ns: totals.write_sync_max_ns,
            },
        ))
    }
}

pub struct LedgerSubscription {
    sender: SyncSender<WriterCommand>,
    replay: VecDeque<PersistedEvent>,
    replay_fetch_after_sequence: u64,
    last_delivered_sequence: u64,
    replay_through_sequence: u64,
    replay_page_events: usize,
    /// #422 LN-TUNE: how long a replay page waits for the writer's reply, the ledger's
    /// (`ledger_observer.writer_reply_timeout_ms`).
    reply_timeout: Duration,
    live: Receiver<PersistedEvent>,
    terminal: Receiver<GlobalLedgerError>,
    terminal_error: Option<GlobalLedgerError>,
    liveness: Option<Arc<()>>,
}

impl LedgerSubscription {
    pub fn recv_timeout(&mut self, timeout: Duration) -> GlobalLedgerResult<PersistedEvent> {
        loop {
            self.check_terminal()?;
            if let Some(event) = self.replay.pop_front() {
                self.check_terminal()?;
                // Workflow #285 R2: the writer accounted for the records between two of a replay.
                let is_next = event.sequence() > self.last_delivered_sequence;
                return self.deliver(event, is_next);
            }
            if self.replay_fetch_after_sequence < self.replay_through_sequence {
                self.fetch_replay_page()?;
                continue;
            }
            let result = self.live.recv_timeout(timeout);
            self.check_terminal()?;
            return match result {
                Ok(event) => {
                    // The replay went through its last sequence, whether that one's record was
                    // delivered or is reclaimed.
                    let before = self
                        .last_delivered_sequence
                        .max(self.replay_through_sequence);
                    let is_next = before.checked_add(1) == Some(event.sequence());
                    self.deliver(event, is_next)
                }
                Err(mpsc::RecvTimeoutError::Timeout) => Err(GlobalLedgerError::request(
                    LedgerCode::SubscriptionTimeout.code(),
                    LedgerLocation::ReceiveSubscription.location(),
                )),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    Err(self.latch_after_terminal_check(GlobalLedgerError::fatal(
                        LedgerCode::WriterUnavailable.code(),
                        LedgerLocation::ReceiveSubscription.location(),
                    )))
                }
            };
        }
    }

    pub fn resume_cursor(&self) -> SubscriptionCursor {
        SubscriptionCursor {
            after_sequence: self.last_delivered_sequence,
        }
    }

    pub const fn replay_through_sequence(&self) -> u64 {
        self.replay_through_sequence
    }

    fn fetch_replay_page(&mut self) -> GlobalLedgerResult<()> {
        self.check_terminal()?;
        let after_sequence = self.replay_fetch_after_sequence;
        let (response, receiver) = mpsc::sync_channel(1);
        if let Err(error) = send_command(
            &self.sender,
            WriterCommand::ReplayPage {
                after_sequence,
                through_sequence: self.replay_through_sequence,
                page_events: self.replay_page_events,
                response,
            },
            LedgerLocation::ReplaySubscription.location(),
        ) {
            return Err(self.latch_after_terminal_check(error));
        }
        let page = match receive_response(
            receiver,
            LedgerLocation::ReplaySubscription.location(),
            self.reply_timeout,
        ) {
            Ok(Ok(page)) => page,
            Ok(Err(error)) | Err(error) => {
                return Err(self.latch_after_terminal_check(error));
            }
        };
        self.check_terminal()?;
        // Workflow #285 R2: the page goes on, its records ascend within what it saw, and a page
        // without any is one of reclaimed records. The writer, which reads the ledger, found each
        // record missing between them reclaimed (`DurableStorage::replay_rows_within`), and its page
        // goes no further than the records before one that is missing otherwise: the next does not go
        // on, and is refused here.
        let ReplayedPage {
            events,
            seen_through,
        } = page;
        let mut last = after_sequence;
        let ascend = events.iter().all(|event| {
            let after_last = event.sequence() > last;
            last = event.sequence();
            after_last
        });
        if !ascend
            || last > seen_through
            || seen_through <= after_sequence
            || seen_through > self.replay_through_sequence
            || events.len() > self.replay_page_events
        {
            return Err(self.latch_terminal(GlobalLedgerError::fatal(
                LedgerCode::SubscriptionReplayInvalid.code(),
                LedgerLocation::ValidateReplayPage.location(),
            )));
        }
        self.replay_fetch_after_sequence = seen_through;
        self.replay.extend(events);
        Ok(())
    }

    /// Hands out `event` when it `is_next`: in a replay after the last one, later right after it.
    fn deliver(
        &mut self,
        event: PersistedEvent,
        is_next: bool,
    ) -> GlobalLedgerResult<PersistedEvent> {
        if !is_next {
            return Err(self.latch_terminal(GlobalLedgerError::fatal(
                LedgerCode::SubscriptionSequenceInvalid.code(),
                LedgerLocation::DeliverSubscription.location(),
            )));
        }
        self.last_delivered_sequence = event.sequence();
        Ok(event)
    }

    fn check_terminal(&mut self) -> GlobalLedgerResult<()> {
        if let Some(error) = &self.terminal_error {
            return Err(error.clone());
        }
        match self.terminal.try_recv() {
            Ok(error) => Err(self.latch_terminal(error)),
            Err(TryRecvError::Empty) => Ok(()),
            Err(TryRecvError::Disconnected) => Err(self.latch_terminal(GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ReceiveSubscriptionTerminal.location(),
            ))),
        }
    }

    fn latch_after_terminal_check(&mut self, fallback: GlobalLedgerError) -> GlobalLedgerError {
        match self.check_terminal() {
            Err(error) => error,
            Ok(()) => self.latch_terminal(fallback),
        }
    }

    fn latch_terminal(&mut self, error: GlobalLedgerError) -> GlobalLedgerError {
        self.replay.clear();
        while self.live.try_recv().is_ok() {}
        self.liveness.take();
        self.terminal_error = Some(error.clone());
        error
    }
}

struct SubscriptionRegistration {
    replay_through_sequence: u64,
    live: Receiver<PersistedEvent>,
    terminal: Receiver<GlobalLedgerError>,
    liveness: Arc<()>,
}

struct ActiveSubscription {
    after_sequence: u64,
    live: SyncSender<PersistedEvent>,
    terminal: SyncSender<GlobalLedgerError>,
    liveness: Weak<()>,
}

impl fmt::Debug for GlobalLedger {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GlobalLedger")
            .field("writer_alive", &self.writer.is_some())
            .finish()
    }
}

impl GlobalLedger {
    /// The default wait bound of one writer reply (`ledger_observer.writer_reply_timeout_ms`,
    /// 10 s); a writer opened with a plan that names one waits [`Self::reply_timeout`].
    pub const REPLY_TIMEOUT: Duration = COMMAND_TIMEOUT;

    /// #422 LN-TUNE: the wait bound of one writer reply this ledger uses
    /// (`ledger_observer.writer_reply_timeout_ms` for the Runtime's writer); boundaries
    /// confirming deferred appends reuse it, but not the ledger's own close, which waits for them
    /// within its close bound.
    pub fn reply_timeout(&self) -> Duration {
        self.reply_timeout
    }

    /// Incident 12-27 (`contracts/ledger-observer.md` §9.1): until the returned waiver is dropped,
    /// this ledger's reads through the writer have no reply limit: each waits for its answer as an
    /// append does, until the writer answers, is sealed (§9.2) or ended. For a start, whose nearly
    /// every failed read fails it: a writer busy in one long commit makes the start late, not
    /// failed. The reads no start makes (a client's: a subscription, a projection, an evidence
    /// target) keep their limit. A ledger opened without a failure plan keeps its limit.
    pub fn waive_reply_limit(&self) -> ReplyLimitWaiver {
        self.reply_limit_waivers
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        ReplyLimitWaiver {
            waivers: Arc::clone(&self.reply_limit_waivers),
        }
    }

    /// Incident 12-27 (`contracts/ledger-observer.md` §9.1): [`Self::waive_reply_limit`] for the
    /// reads this thread alone sends until the returned waiver is dropped. For the reads of a
    /// running Runtime that cannot go on without their answer: a slow writer makes them late, as it
    /// makes an append. It is taken around those reads and nothing else: a read whose caller goes on
    /// without the answer keeps its limit, on this thread too, and so does every other thread's.
    pub fn waive_reply_limit_on_this_thread(&self) -> ThreadReplyLimitWaiver<'_> {
        self.waived_threads.add(thread::current().id());
        ThreadReplyLimitWaiver {
            ledger: self,
            on_this_thread: std::marker::PhantomData,
        }
    }

    /// Whether this ledger's reads have no reply limit now: on every thread, or on this one.
    fn reply_limit_waived(&self) -> bool {
        self.reply_limit_waivers
            .load(std::sync::atomic::Ordering::Acquire)
            > 0
            || self.waived_threads.contains(thread::current().id())
    }

    /// The writer's reply to a read of `operation` (or to a retention command, which only a start
    /// must not lose to a slow writer): waited for at most the reply limit
    /// (`writer_response_timeout` past it), or as a write's while the limit is waived. Past the
    /// limit a sealed writer is not a slow one: nobody answers what was sent to it after the seal,
    /// so the read is `ledger_write_failed`, fatal, as every sealed writer answers.
    fn receive_reply<T>(
        &self,
        receiver: Receiver<T>,
        operation: Location,
    ) -> GlobalLedgerResult<T> {
        if self.reply_limit_waived() {
            return self.receive_written(receiver, operation);
        }
        receive_response(receiver, operation, self.reply_timeout).map_err(|error| {
            if !error.is_fatal() && self.queue.writer_sealed() {
                write_failure::sealed_error()
            } else {
                error
            }
        })
    }

    /// Incident 12-27 (`contracts/ledger-observer.md` §9.1, §9.5): the writer's reply to a write of
    /// `operation`, waited for until the write ended, however long the writer is busy: a write
    /// whose caller stopped waiting is written all the same, so its caller must neither fail for
    /// the wait nor send it again. What ends the wait early is the writer's own end: the probe
    /// found what the writer has in hand, an attempt or anything else (`probe_loop`), stuck for
    /// `flush_attempt_stall_ms` (or the writer sealed itself for another reason, §9.2), which is
    /// `ledger_write_failed` as every sealed writer answers, or its thread ended,
    /// `writer_unavailable`; both fatal. The caller looks for either every
    /// `health_probe_interval_ms`, the probe's own period: a stuck writer answers nobody. A writer
    /// without a failure plan has no probe to judge it; its callers keep the reply limit.
    fn receive_written<T>(
        &self,
        receiver: Receiver<T>,
        operation: Location,
    ) -> GlobalLedgerResult<T> {
        let Some(look) = self.queue.probe_interval() else {
            return receive_response(receiver, operation, self.reply_timeout);
        };
        loop {
            match receiver.recv_timeout(look) {
                Ok(reply) => return Ok(reply),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(GlobalLedgerError::fatal(
                        LedgerCode::WriterUnavailable.code(),
                        operation,
                    ));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let ended = if self.queue.writer_sealed() {
                write_failure::sealed_error()
            } else if self.writer.as_ref().is_none_or(JoinHandle::is_finished) {
                GlobalLedgerError::fatal(LedgerCode::WriterUnavailable.code(), operation)
            } else {
                continue;
            };
            // A reply sent before the writer ended is this caller's answer.
            return receiver.try_recv().map_err(|_| ended);
        }
    }

    /// Does not enqueue a writer command or wait for an I/O lock.
    pub fn sample_commit_statistics(&self) -> GlobalLedgerResult<GlobalLedgerCommitObservation> {
        self.check_writer_health()?;
        let sample = self.commit_statistics.sample()?;
        self.check_writer_health()?;
        Ok(sample)
    }

    /// Workflow #381 R6: the writer's busiest work since the previous call, which opens a new
    /// window. Does not enqueue a writer command.
    pub fn take_writer_peak(&self) -> LedgerWriterPeak {
        self.commit_statistics.take_writer_peak()
    }

    /// LN-5 (#422, LEAN-L §3.3): the events of one page of a paged history read: the configured
    /// `ledger_observer.history_page_rows`, at most a query page's limit (1024). Does not
    /// enqueue a writer command.
    pub fn history_page_events(&self) -> usize {
        self.history_page_rows.min(MAX_QUERY_PAGE_EVENTS)
    }

    /// LN-9 (#422, LEAN-L §6.3): what the background scrub found, once it found it: the failure
    /// a full verification gives for the same damage, with its code and operation (or the failure
    /// that stopped the scrub), fatal. The Runtime's host latches it as a Global failure. `None`
    /// while the scrub finds nothing, and for a ledger without a scrub. A finding stays
    /// readable; the close returns it only if no poll saw it. Does not enqueue a writer command.
    pub fn scrub_finding(&self) -> Option<GlobalLedgerError> {
        self.scrub
            .as_ref()
            .and_then(sqlite::scrub::ScrubThread::finding)
    }

    /// #422 LN-7c R (`contracts/ledger-observer.md` §11.7): what the background scrub found wrong
    /// with the derived frame index (`ledger_index_mismatch` of `verify_ledger_frame_refs`, with
    /// what and where in its detail), once it found it. Non-fatal: the host does not latch it,
    /// the Runtime keeps running, and the scrub marked the extent untrusted so that the next
    /// writer open rebuilds the index. Does not enqueue a writer command.
    pub fn scrub_frame_refs_finding(&self) -> Option<GlobalLedgerError> {
        self.scrub
            .as_ref()
            .and_then(sqlite::scrub::ScrubThread::frame_refs_finding)
    }

    /// LN-9: the scrub's rate from its next chunk on (`ledger_observer.scrub_rows_per_second`,
    /// settable), `1..=100000`; any other value is `invalid_ledger_config`. A ledger without a
    /// scrub has no rate to change. Workflow #468 S2a: the run index's background fill takes the
    /// same rate from its next page on, in records looked at.
    pub fn set_scrub_rows_per_second(&self, rows_per_second: u64) -> GlobalLedgerResult<()> {
        if !sqlite::scrub::valid_rate(rows_per_second) {
            return Err(sqlite::scrub::invalid_config());
        }
        if let Some(scrub) = &self.scrub {
            scrub.set_rows_per_second(rows_per_second);
        }
        if let Some(run_facts) = &self.run_facts {
            run_facts.set_rows_per_second(rows_per_second);
        }
        Ok(())
    }

    /// Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): what the run index's background
    /// fill and the writer handed out since the previous call, oldest first: the lines
    /// `run_facts=building`, `run_facts=complete` and `run_facts=stalled` (one a stop of the
    /// extent, once its batch committed), and the fill's non-fatal findings, each cause once in
    /// each direction. Workflow #468 S2b: also the scrub's non-fatal findings about the run index
    /// (`ledger_index_mismatch` of `verify_ledger_run_facts`, at most one a pass), after which the
    /// fill resets the index. actingd prints each; nothing is latched. Empty for a ledger without
    /// the fill (no scrub). Does not enqueue a writer command.
    pub fn take_run_facts_reports(&self) -> Vec<LedgerRunFactsReport> {
        self.run_facts
            .as_ref()
            .map(sqlite::run_facts::RunFactsThread::take_reports)
            .unwrap_or_default()
    }

    /// Workflow #285 M1 (`contracts/ledger-observer.md` §11.10): the usage tally from
    /// `from_segment` on, in one snapshot of the ledger: by segment and event type the records the
    /// ledger holds and the bytes of their canonical records, and whether each segment is counted
    /// whole. It reads the tally's two tables on a connection of its own and no record. What the
    /// writer committed since it last wrote the tables is not in it. Only a formal writer has one;
    /// any other answers `writer_unavailable`. No failure of it is fatal. Does not enqueue a writer
    /// command.
    pub fn usage_tally(&self, from_segment: u64) -> GlobalLedgerResult<LedgerUsageTally> {
        let database = self.frame_query_database.as_ref().ok_or_else(|| {
            GlobalLedgerError::request(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::LedgerUsageTally.location(),
            )
        })?;
        sqlite::usage_tally::read(database, from_segment)
    }

    /// Workflow #285 M1 (`contracts/ledger-observer.md` §11.10): what the writer said about its
    /// usage tally since the previous call, oldest first: the tables took no counts
    /// (`usage_tally=failed`, once until they take some again), or records are left uncounted
    /// (`usage_tally=uncounted`). actingd prints each; no batch failed for it and nothing is
    /// latched. Does not enqueue a writer command.
    pub fn take_usage_tally_lines(&self) -> Vec<LedgerUsageTallyLine> {
        self.usage_tally.take()
    }

    /// Since 0.12.196 (`contracts/ledger-observer.md` §15): how far the background scrub is: the end
    /// of its latest round, the pass under way and the latest whole-file check that was cut off.
    /// While the scrub looks for where the one before this open stood, its phase is `searching`.
    /// `None` for a ledger without a scrub or whose scrub keeps no progress, and until the scrub's
    /// thread has read the ledger's head. Does not enqueue a writer command.
    pub fn check_status(&self) -> Option<actingcommand_contract::LedgerCheckStatus> {
        self.scrub
            .as_ref()
            .and_then(sqlite::scrub::ScrubThread::status)
    }

    /// What the ledger's storage threads said since the previous call (`contracts/ledger-observer.md`
    /// §15): the tables the scrub's whole-file check put off because of the log
    /// (`ledger_whole_file_check_stopped`), since 0.12.196 with where the scrub stood at the open and
    /// since 0.12.200 each table found sound (`ledger_check_progress`), a round's end (`ledger_check_round_ended`) and a round missing for
    /// too long (`ledger_check_overdue`), then the edges of the write-ahead log's background copy
    /// (`ledger_wal_checkpoint_failed`, `ledger_wal_over_limit`), which are records of the ledger
    /// too. actingd writes each; nothing is latched. Empty for a ledger without a scrub. Does not
    /// enqueue a writer command.
    pub fn take_storage_reports(&self) -> Vec<LedgerStorageReport> {
        let mut reports = self
            .scrub
            .as_ref()
            .map(sqlite::scrub::ScrubThread::take_reports)
            .unwrap_or_default();
        if let Some(wal) = &self.wal {
            reports.extend(wal.take_reports());
        }
        reports
    }

    /// Since 0.12.205 (`contracts/capacity-admission.md`, "How much is stored and how long the disk
    /// lasts"): how large this writer's database is now, read for `operation` from its first page and
    /// its files' lengths on a read-only connection of its own
    /// ([`RuntimeDatabase::file_usage`](actingcommand_runtime_database::RuntimeDatabase::file_usage)):
    /// no record is read, whatever the history holds. `None` for a writer without a database of its
    /// own (only a formal one has it). Does not enqueue a writer command.
    pub fn database_usage(
        &self,
        operation: Location,
    ) -> Option<
        actingcommand_runtime_database::RuntimeDatabaseResult<
            actingcommand_runtime_database::DatabaseFileUsage,
        >,
    > {
        self.frame_query_database
            .as_ref()
            .map(|database| database.file_usage(operation))
    }

    /// Workflow #285 (since 0.12.206; `contracts/ledger-store.md`, "Ledger holds"): where the time
    /// `at_unix_ms` stands among the records: a record no later than it whose next is later, found by
    /// halving the sequences on a read-only connection of its own, one record's time a step (about 25
    /// in thirty million records); the time index is not walked. Where neighbouring records' times step
    /// back there is more than one such place, and it is one of them. What the writer has not committed
    /// yet is not seen. Only a formal writer has the connection; any other answers
    /// `writer_unavailable`. No failure of it is fatal. Does not enqueue a writer command.
    pub fn sequence_at(&self, at_unix_ms: u64) -> GlobalLedgerResult<LedgerSequenceAt> {
        sqlite::point_read::sequence_at(self.point_read_database()?, at_unix_ms)
    }

    /// Workflow #285 (since 0.12.206): the first and the last record of the run `run_id`, and the
    /// application one of them names, by the run's link index on a read-only connection of its own;
    /// `None` when the ledger has no record of it. As [`Self::sequence_at`] otherwise.
    pub fn run_span(
        &self,
        run_id: actingcommand_contract::RunId,
    ) -> GlobalLedgerResult<Option<LedgerRunSpan>> {
        sqlite::point_read::run_span(self.point_read_database()?, run_id)
    }

    /// Workflow #285 R9a (since 0.12.206; `contracts/ledger-observer.md` §11.12): of `runs`, those the
    /// ledger says some records of were reclaimed, in their order, with which, how many and when. Of a
    /// ledger that has every record only its format's number is read. A run whose row does not read is
    /// answered with the code of why. As [`Self::sequence_at`] otherwise.
    pub fn reclaimed_runs(
        &self,
        runs: &[actingcommand_contract::RunId],
    ) -> GlobalLedgerResult<Vec<actingcommand_contract::ReclaimedRun>> {
        sqlite::reclaimed_runs::of_runs(self.point_read_database()?, runs)
    }

    /// Workflow #285 R3 (since 0.12.206; `contracts/ledger-observer.md` §11.12): from which position on
    /// the facts can be told in a ledger that may be without some of its records. Of the fact records
    /// through it each key's last `fact.published` and its last `fact.invalidated` are always there,
    /// and every one after it is. 0 when none of them was reclaimed; `None` for a ledger that has every
    /// record: one of format 2, and a candidate's, which alone has no connection of its own. As
    /// [`Self::sequence_at`] otherwise.
    pub fn facts_kept_from(&self) -> GlobalLedgerResult<Option<u64>> {
        self.frame_query_database
            .as_deref()
            .map_or(Ok(None), sqlite::point_read::facts_kept_from)
    }

    /// Workflow #285 R3: on which side of `position` the record `event_id` lies, or lay before it was
    /// reclaimed, when it is known to lie between two others, whose sequences are `between`. One that is
    /// not there although nothing between them was reclaimed is `sequence_discontinuity`, which fails
    /// this read alone. As [`Self::sequence_at`] otherwise.
    pub fn record_side(
        &self,
        event_id: &EventId,
        between: (u64, u64),
        position: u64,
    ) -> GlobalLedgerResult<LedgerRecordSide> {
        sqlite::point_read::record_side(self.point_read_database()?, event_id, between, position)
    }

    /// This writer's database, for its point reads.
    fn point_read_database(
        &self,
    ) -> GlobalLedgerResult<&actingcommand_runtime_database::RuntimeDatabase> {
        self.frame_query_database.as_deref().ok_or_else(|| {
            GlobalLedgerError::request(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::LedgerPointRead.location(),
            )
        })
    }

    /// #422 LN-7c Q (final-query §1.2): a frame query on its own read-only connection to this
    /// writer's database, which `stop` interrupts within a statement. Only a formal writer has
    /// one; any other answers `writer_unavailable` (not fatal). Does not enqueue a writer command.
    pub fn frame_query(&self, stop: FrameQueryStop) -> GlobalLedgerResult<FrameQuery> {
        let database = self.frame_query_database.as_ref().ok_or_else(|| {
            GlobalLedgerError::request(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::QueryFrameRetention.location(),
            )
        })?;
        FrameQuery::open(Arc::clone(database), stop, self.read_check_vm_steps)
    }

    /// #422 QR-1: why the Runtime's writer has no reader pool: the failure that kept its read-only
    /// connections from opening (`state_database_journal_invalid`, `database_maintenance_sql_failed`
    /// or the open's own code). The writer then reads the view pages, as before the pool; the
    /// Runtime says so as a warning. `None` when the pool runs, and for a ledger that has none
    /// (no failure plan). Does not enqueue a writer command.
    pub fn reader_pool_finding(&self) -> Option<&GlobalLedgerError> {
        self.reader_pool_finding.as_ref()
    }

    /// #422 QR-1: whether the view pages (#422 RA-1: and the artifact resolutions) are read by the
    /// reader pool, off the writer thread; not once every reader of the pool ended (fix 1).
    pub fn reads_off_writer(&self) -> bool {
        self.reader_pool
            .as_ref()
            .is_some_and(reader_pool::ReaderPool::serving)
    }

    /// #422 QR-1 fix 1 (review L-6): what the reader pool found while the Runtime runs, each
    /// once, for the Runtime to say as a warning as it says `reader_pool_finding` at its start:
    /// the first reader that ended unexpectedly (`writer_panicked` of `query_ledger_view`), and
    /// once no reader is left, that the writer reads the view pages again (`writer_panicked` of
    /// `project_ledger_view_page`). Nothing is fatal. Empty for a ledger without a pool. Does
    /// not enqueue a writer command.
    pub fn take_reader_pool_findings(&self) -> Vec<GlobalLedgerError> {
        self.reader_pool
            .as_ref()
            .map(reader_pool::ReaderPool::take_findings)
            .unwrap_or_default()
    }

    /// #422 W1-8 (P29; QR-1 review L-4 follow-up): the view pages the reader pool read since the
    /// writer opened, with their times, for the Runtime to show while it runs; `None` for a
    /// ledger without a reader pool. Does not enqueue a writer command.
    pub fn reader_pool_pages(&self) -> Option<LedgerReaderPoolPages> {
        self.reader_pool
            .as_ref()
            .map(reader_pool::ReaderPool::pages)
    }

    /// #422 W1-8 (P30; #422 6463703245): the committed head as the writer last published it for
    /// its reader pool, read without a writer command, so a read of the head never waits behind
    /// the writer's work. The writer publishes after every commit and before it answers the
    /// commit's appends, so the head names every append that was answered; a record captured and
    /// not flushed yet is not in it (`latest_sequence` flushes it first). A writer that ended, or
    /// that its probe sealed, answers as `latest_sequence` would: `writer_unavailable` or the
    /// sealed writer's `ledger_write_failed`, both fatal. A ledger that publishes no point (no
    /// failure plan, or a medium the pool does not read) reads `latest_sequence`.
    pub fn published_head(&self) -> GlobalLedgerResult<u64> {
        let Some(point) = self
            .read_points
            .as_ref()
            .and_then(|points| points.current())
        else {
            return self.latest_sequence();
        };
        if self.writer.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::LatestSequence.location(),
            ));
        }
        if self.queue.writer_sealed() {
            return Err(write_failure::sealed_error());
        }
        Ok(point.head)
    }

    pub fn check_writer_health(&self) -> GlobalLedgerResult<()> {
        match self.writer.as_ref() {
            Some(writer) if !writer.is_finished() => Ok(()),
            _ => Err(GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ReadWriterHealth.location(),
            )),
        }
    }

    #[cfg(test)]
    pub fn open(config: GlobalLedgerConfig) -> GlobalLedgerResult<Self> {
        Self::open_with_store(config, SegmentStore::open)
    }

    pub fn open_read_only<F>(
        config: GlobalLedgerReadOnlyConfig,
        verify_artifact: F,
    ) -> GlobalLedgerResult<GlobalLedgerReadOnly>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        GlobalLedgerReadOnly::open(config, verify_artifact)
    }

    #[cfg(test)]
    pub fn open_with_artifact_verifier<F>(
        config: GlobalLedgerConfig,
        verifier: F,
    ) -> GlobalLedgerResult<Self>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        Self::open_with_store(config, move |config| {
            SegmentStore::open_with_artifact_verifier(config, verifier)
        })
    }

    /// Explicit SQLite candidate assembly; Runtime startup uses LedgerMaintenance.
    pub fn open_sqlite_candidate(
        config: GlobalLedgerConfig,
        database: Arc<actingcommand_runtime_database::RuntimeDatabase>,
    ) -> GlobalLedgerResult<Self> {
        Self::open_with_store(config, move |config| {
            sqlite::SqliteLedgerStore::open(
                config,
                database,
                None::<fn(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>>,
            )
        })
    }

    pub fn open_sqlite_candidate_with_artifact_verifier<F>(
        config: GlobalLedgerConfig,
        database: Arc<actingcommand_runtime_database::RuntimeDatabase>,
        verifier: F,
    ) -> GlobalLedgerResult<Self>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        Self::open_with_store(config, move |config| {
            sqlite::SqliteLedgerStore::open(config, database, Some(verifier))
        })
    }

    pub fn open_sqlite_candidate_read_only<F>(
        config: GlobalLedgerReadOnlyConfig,
        database: Arc<actingcommand_runtime_database::RuntimeDatabase>,
        verifier: F,
    ) -> GlobalLedgerResult<SqliteLedgerReadOnly>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        SqliteLedgerReadOnly::open(config, database, verifier)
    }

    /// Opens the ledger over `open_store`'s store. Since 0.12.193 the write-ahead log's background
    /// copy starts before the store opens; an open that fails ends it as a close does, and what it
    /// said is in the failure's detail.
    fn open_with_store<S, F>(config: GlobalLedgerConfig, open_store: F) -> GlobalLedgerResult<Self>
    where
        S: LedgerStore,
        F: FnOnce(GlobalLedgerConfig) -> GlobalLedgerResult<S>,
    {
        let (close_timeout, clock) = (config.close_timeout, Arc::clone(&config.clock));
        let mut wal = None;
        match Self::open_beside_log_copy(config, open_store, &mut wal) {
            Ok(mut ledger) => {
                ledger.wal = wal;
                Ok(ledger)
            }
            Err(error) => Err(match wal {
                Some(wal) => wal
                    .finish(&CloseBound::starting(close_timeout, clock))
                    .iter()
                    .fold(error, GlobalLedgerError::with_storage_report),
                None => error,
            }),
        }
    }

    /// The open itself; the log's copy it starts is left in `log_copy`, whatever becomes of it.
    fn open_beside_log_copy<S, F>(
        mut config: GlobalLedgerConfig,
        open_store: F,
        log_copy: &mut Option<sqlite::wal_checkpoint::WalCheckpointThread>,
    ) -> GlobalLedgerResult<Self>
    where
        S: LedgerStore,
        F: FnOnce(GlobalLedgerConfig) -> GlobalLedgerResult<S>,
    {
        config.validate()?;
        let capacity = config.ingress_capacity;
        let subscription_capacity = config.subscription_capacity;
        let reply_timeout = config.reply_timeout;
        let history_page_rows = config.history_page_rows;
        // LN-9 (#422): the writer's scrub, with the database it reads.
        let scrub = config.scrub.clone().zip(config.scrub_database.clone());
        // Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): a writer with a scrub fills
        // its run index in the background, at the scrub's pace; the store's batches tell the fill
        // where the index stopped.
        let run_facts = scrub.as_ref().map(|(policy, database)| {
            (
                sqlite::run_facts::RunFactsShared::new(policy, database.root()),
                Arc::clone(database),
            )
        });
        config.run_facts = run_facts.as_ref().map(|(shared, _)| Arc::clone(shared));
        // Workflow #285 M1: the lines of this writer's usage tally, its open's included.
        config.usage_tally = Arc::default();
        let usage_tally = Arc::clone(&config.usage_tally);
        // Since 0.12.193: the write-ahead log's background copy, whose measure of the log the
        // scrub's whole-file check watches.
        let wal = scrub.as_ref().and_then(|(policy, database)| {
            policy.wal_checkpoint().map(|wal| {
                sqlite::wal_checkpoint::WalShared::new(wal.clone(), Arc::clone(database))
            })
        });
        // #422 LN-7c Q: a formal writer's frame queries read the same database.
        let frame_query_database = config.scrub_database.clone();
        let read_check_vm_steps = config.read_check_vm_steps;
        let failure = config.write_failure.clone();
        // #411 A51: the read budget and the close bound, on the writer's clock.
        let close_timeout = config.close_timeout;
        let clock = Arc::clone(&config.clock);
        let writer_work = Arc::new(WriterWork::default());
        // #422 QR-1: the Runtime's writer (a failure plan and its database) reads its view pages
        // on a reader pool, at the points it publishes.
        let pool_settings = config
            .scrub_database
            .clone()
            .filter(|_| config.write_failure.is_some())
            .map(|database| reader_pool::ReaderSettings {
                database,
                points: Arc::new(reader_pool::ReadPoints::default()),
                clock: Arc::clone(&config.clock),
                read_budget: config.read_budget,
                read_check_vm_steps: config.read_check_vm_steps,
                history_page_rows: config.history_page_rows,
                history_scan_rows: config.history_scan_rows,
                lab_relations_timeout: config.lab_relations_timeout,
            });
        let reader_threads = config.reader_threads;
        // #422 W1-8 (P30): the ledger reads the published head from the same points.
        let read_points = pool_settings
            .as_ref()
            .map(|settings| Arc::clone(&settings.points));
        let context = WriterContext {
            clock: Arc::clone(&config.clock),
            read_budget: config.read_budget,
            read_check_vm_steps: config.read_check_vm_steps,
            read_overrun_report: config
                .write_failure
                .as_ref()
                .and_then(|state| state.plan().read_overrun_report().cloned()),
            work: Arc::clone(&writer_work),
            points: pool_settings
                .as_ref()
                .map(|settings| Arc::clone(&settings.points)),
        };
        let (sender, receiver) = mpsc::sync_channel(capacity);
        // Workflow #383 AO-2 (§7): the capture queue every write passes; it wakes the writer
        // through the writer's own queue.
        let queue = Arc::new(capture::CaptureQueue::new(
            config.capture_policy.clone(),
            failure.clone(),
            sender.clone(),
        )?);
        // Workflow #383 AO-1: the probe answers the queued commands when it seals a stalled
        // writer (§9.2), so the queue is shared; only the writer receives while it runs.
        let receiver = Arc::new(Mutex::new(receiver));
        let writer_receiver = Arc::clone(&receiver);
        let writer_failure = failure.clone();
        let writer_queue = Arc::clone(&queue);
        let (store_sender, store_receiver) = mpsc::sync_channel(0);
        let writer = thread::Builder::new()
            .name("actingcommand-global-ledger".to_string())
            .spawn(move || {
                let store = store_receiver.recv().map_err(|_| {
                    GlobalLedgerError::fatal(
                        LedgerCode::WriterStartCancelled.code(),
                        LedgerLocation::StartWriter.location(),
                    )
                })?;
                writer_loop(
                    store,
                    &writer_receiver,
                    subscription_capacity,
                    writer_failure.as_deref(),
                    &writer_queue,
                    &context,
                )
            })
            .map_err(|error| {
                queue.disconnect();
                GlobalLedgerError::io(
                    LedgerCode::WriterSpawnFailed.code(),
                    LedgerLocation::SpawnWriter.location(),
                    &error,
                )
            })?;

        // Since 0.12.193: the log's copy leaves the commits before the store opens, so neither the
        // open's own commits nor an append of this ledger makes it: what a process that did not
        // close left in the log is copied beside the start, not by its first commit. A copy that
        // does not start is said, and the commits go on making it.
        *log_copy = wal
            .clone()
            .map(|shared| sqlite::wal_checkpoint::WalCheckpointThread::start(shared, &queue));

        let store = match open_store(config) {
            Ok(store) => store,
            Err(store_error) => {
                drop(store_sender);
                drop(sender);
                queue.disconnect();
                join_cancelled_writer(writer)?;
                return Err(store_error);
            }
        };
        let commit_statistics = store.commit_statistics();
        // #422 QR-1: the opened store's point is the readers' first; a pool whose connections do
        // not open leaves the pages to the writer, and its failure is kept for the Runtime's
        // warning (`reader_pool_finding`). Fix 1 (review L-4): the pool's pages are recorded in
        // the writer's commit statistics, as the writer's own pages were.
        let (reader_pool, reader_pool_finding) = match pool_settings {
            Some(settings) => {
                settings.points.publish(&store);
                match reader_pool::ReaderPool::start(
                    settings,
                    Arc::clone(&commit_statistics),
                    reader_threads,
                    capacity,
                ) {
                    Ok(pool) => (Some(pool), None),
                    Err(error) => (None, Some(error)),
                }
            }
            None => (None, None),
        };
        match store_sender.send(store) {
            Ok(()) => {
                let weak_queue = Arc::downgrade(&receiver);
                drop(receiver);
                let started = failure
                    .clone()
                    .map(|state| {
                        WriteProbe::start(
                            state,
                            weak_queue,
                            Arc::clone(&queue),
                            Arc::clone(&writer_work),
                        )
                    })
                    .transpose()
                    .and_then(|probe| {
                        // Workflow #383 AO-2: only a writer with a failure plan spills.
                        match failure
                            .is_some()
                            .then(|| capture::SpillThread::start(Arc::clone(&queue)))
                            .transpose()
                        {
                            Ok(spill) => Ok((probe, spill)),
                            Err(error) => {
                                if let Some(probe) = probe {
                                    let _ = probe.finish();
                                }
                                Err(error)
                            }
                        }
                    });
                let (probe, spill) = match started {
                    Ok(started) => started,
                    Err(error) => {
                        // The writer has the store: dropping the queue ends it, and it closes the
                        // store as at any end of its queue.
                        drop(sender);
                        queue.disconnect();
                        return Err(match writer.join() {
                            Ok(closed) => error.with_close_result(closed),
                            Err(_) => error,
                        });
                    }
                };
                // LN-9 (#422, LEAN-L §6): the scrub starts once the writer runs; it reads on its
                // own connection and stops first at the close. Workflow #468 S2b: what it finds
                // wrong with the run index goes to the run index's fill, which resets the index.
                let scrub_run_facts = run_facts.as_ref().map(|(shared, _)| Arc::clone(shared));
                let scrub = match scrub
                    .map(|(policy, database)| {
                        sqlite::scrub::ScrubThread::start(
                            database,
                            policy,
                            scrub_run_facts,
                            wal,
                            Arc::clone(&queue),
                        )
                    })
                    .transpose()
                {
                    Ok(scrub) => scrub,
                    Err(error) => {
                        let probe = probe.map_or(Ok(()), WriteProbe::finish);
                        drop(sender);
                        queue.disconnect();
                        let closed = writer.join().unwrap_or_else(|_| {
                            Err(GlobalLedgerError::fatal(
                                LedgerCode::WriterPanicked.code(),
                                LedgerLocation::JoinWriter.location(),
                            ))
                        });
                        let spill = spill.map_or(Ok(()), capture::SpillThread::finish);
                        return Err(error.with_close_result(probe.and(closed).and(spill)));
                    }
                };
                // Workflow #468 S2a: the run index's fill starts last, once the writer open is
                // done; it never fails the open (a thread that does not start is its finding).
                let run_facts = run_facts.map(|(shared, database)| {
                    sqlite::run_facts::RunFactsThread::start(shared, database, history_page_rows)
                });
                Ok(Self {
                    history_page_rows,
                    sender: Some(sender),
                    writer: Some(writer),
                    commit_statistics,
                    deferred: Mutex::new(Vec::new()),
                    reply_timeout,
                    reply_limit_waivers: Arc::default(),
                    waived_threads: WaivedThreads::default(),
                    probe,
                    queue,
                    spill,
                    close_timeout,
                    clock,
                    writer_work,
                    scrub,
                    run_facts,
                    usage_tally,
                    // `open_with_store` hands it over.
                    wal: None,
                    closing_reports: Vec::new(),
                    frame_query_database,
                    read_check_vm_steps,
                    reader_pool,
                    reader_pool_finding,
                    read_points,
                })
            }
            Err(mpsc::SendError(store)) => {
                drop(sender);
                queue.disconnect();
                let close_result = store.close();
                let join_result = join_cancelled_writer(writer);
                close_result?;
                join_result?;
                Err(GlobalLedgerError::fatal(
                    LedgerCode::WriterUnavailable.code(),
                    LedgerLocation::StartWriter.location(),
                ))
            }
        }
    }

    /// Workflow #383 AO-2 (`contracts/ledger-observer.md` §2, §2.1): this writer's capture
    /// interface, flush barrier and tier read; its captures are sanitized with `fingerprinter`.
    pub fn capture_handle(
        &self,
        fingerprinter: Arc<dyn SecretFingerprinter + Send + Sync>,
    ) -> LedgerCaptureHandle {
        LedgerCaptureHandle::new(Arc::clone(&self.queue), fingerprinter, self.reply_timeout)
    }

    /// Workflow #383 AO-2 (§14.1 T3): the capture queue's tier, its memory segment and its dump
    /// segment, read from memory.
    pub fn capture_status(&self) -> LedgerCaptureStatus {
        self.queue.status()
    }

    /// Commits one fact and its named internal database work on the existing writer.
    /// Workflow #383 AO-2: the record passes the capture queue in capture order and commits
    /// alone, with its work, on the flush thread (G15). Incident 12-27: waited for as `append` is.
    pub fn append_transaction(
        &self,
        draft: SanitizedEventDraft,
        work: Box<dyn LedgerTransactionWork>,
    ) -> GlobalLedgerResult<PersistedEvent> {
        self.writer_ready(LedgerLocation::AppendTransaction.location())?;
        let (response, receiver) = mpsc::sync_channel(1);
        self.queue
            .capture_draft(draft, Some(work), capture::Reply::Joint(response));
        self.receive_written(receiver, LedgerLocation::AppendTransaction.location())?
    }

    /// Whether the writer runs to take a record.
    fn writer_ready(&self, operation: Location) -> GlobalLedgerResult<()> {
        if self.sender.is_none() {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                operation,
            ));
        }
        Ok(())
    }

    /// Appends one fact and waits until it is written. Incident 12-27
    /// (`contracts/ledger-observer.md` §9.5): with the Runtime's writer the wait has no limit of its
    /// own; it ends early only when the probe found the writer stuck or the writer ended, both
    /// fatal. No caller sends a record again for a slow writer: the first one is written.
    pub fn append(&self, draft: SanitizedEventDraft) -> GlobalLedgerResult<PersistedEvent> {
        self.append_request(draft, false).0
    }

    /// Observes the same append and returns its original result unchanged.
    /// Queue rejection or a missing reply leaves inner spans unobserved/incomplete.
    /// Response transport, caller wakeup and later subscription delivery are outside
    /// these spans. A backend error retains its original partial-commit semantics.
    /// Workflow #383 AO-2: the send span is the capture into the capture queue; the writer
    /// receives the record when its flush takes it.
    pub fn append_with_observation(&self, draft: SanitizedEventDraft) -> LedgerAppendOutcome {
        self.append_request(draft, true)
    }

    fn append_request(&self, draft: SanitizedEventDraft, observe: bool) -> LedgerAppendOutcome {
        let mut observation = observe.then(LedgerAppendObservation::default);
        let result = (|| {
            self.writer_ready(LedgerLocation::AppendEvent.location())?;
            let (response, receiver) = mpsc::sync_channel(1);
            let queued_at = observe.then(Instant::now);
            observation = queued_at.map(LedgerAppendObservation::sent);
            if let Some(value) = &mut observation {
                value.send.begin(Instant::now());
            }
            self.queue.capture_draft(
                draft,
                None,
                capture::Reply::Append {
                    response,
                    observation: queued_at
                        .map(|queued_at| Box::new(LedgerAppendObservation::sent(queued_at))),
                },
            );
            if let Some(value) = &mut observation {
                value.send.finish(Instant::now(), true);
            }
            self.receive_written(receiver, LedgerLocation::AppendEvent.location())
        })();
        match result {
            Ok((result, Some(value))) => (
                result,
                Some(value.with_send(
                    observation.map_or_else(LedgerAppendSpan::default, |local| local.send),
                )),
            ),
            Ok(reply) => reply,
            Err(error) => (Err(error), observation),
        }
    }

    /// Accepts one fact into the capture queue without awaiting its reply: same queue,
    /// store transaction, subscription delivery and capture order as `append`. Acceptance is
    /// not commit; the outcome is known only when `confirm_deferred` returns it as committed or
    /// failed. The returned event id exists before commit, so callers must not link to it until
    /// it is confirmed. Workflow #383 AO-2: the capture queue never refuses a record; it spills
    /// under pressure instead (§7).
    pub fn append_deferred(
        &self,
        draft: SanitizedEventDraft,
    ) -> GlobalLedgerResult<DeferredAppend> {
        self.writer_ready(LedgerLocation::AppendDeferred.location())?;
        let event_id = *draft.event_id();
        let event_type = draft.event_type();
        let (response, receiver) = mpsc::sync_channel(1);
        // Held across the capture so a concurrent confirmation cannot miss this reply.
        let mut deferred = self.deferred_replies(LedgerLocation::AppendDeferred.location())?;
        self.queue.capture_draft(
            draft,
            None,
            capture::Reply::Append {
                response,
                observation: None,
            },
        );
        let ticket = deferred.len();
        deferred.push(PendingReply {
            receiver,
            event_type,
            enqueued_at: Instant::now(),
        });
        Ok(DeferredAppend { ticket, event_id })
    }

    /// Confirms deferred appends at a boundary: every reply that has already arrived is
    /// drained without blocking, then the rest are awaited oldest first until `deadline`
    /// elapses. Each failed reply is kept verbatim, never merged or downgraded; replies
    /// still missing at the deadline stay pending and are counted. A zero deadline is a
    /// drain-only confirmation.
    pub fn confirm_deferred(&self, deadline: Duration) -> GlobalLedgerResult<DeferredSummary> {
        let mut deferred = self.deferred_replies(LedgerLocation::ConfirmDeferred.location())?;
        let mut summary = DeferredSummary::default();
        let mut waiting = Vec::new();
        for pending in deferred.drain(..) {
            match pending.receiver.try_recv() {
                Ok((result, _)) => summary.record(result),
                Err(TryRecvError::Empty) => waiting.push(pending),
                Err(TryRecvError::Disconnected) => summary.record(Err(GlobalLedgerError::fatal(
                    LedgerCode::WriterUnavailable.code(),
                    LedgerLocation::ConfirmDeferred.location(),
                ))),
            }
        }
        let started = Instant::now();
        for pending in waiting {
            let remaining = deadline.saturating_sub(started.elapsed());
            match pending.receiver.recv_timeout(remaining) {
                Ok((result, _)) => summary.record(result),
                Err(mpsc::RecvTimeoutError::Timeout) => deferred.push(pending),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    summary.record(Err(GlobalLedgerError::fatal(
                        LedgerCode::WriterUnavailable.code(),
                        LedgerLocation::ConfirmDeferred.location(),
                    )))
                }
            }
        }
        summary.pending = deferred.len();
        Ok(summary)
    }

    fn deferred_replies(
        &self,
        operation: Location,
    ) -> GlobalLedgerResult<MutexGuard<'_, Vec<PendingReply>>> {
        self.deferred.lock().map_err(|_| {
            GlobalLedgerError::fatal(LedgerCode::DeferredRepliesPoisoned.code(), operation)
        })
    }

    /// A reply still pending when the writer is asked to stop; never a silent drop.
    fn deferred_unconfirmed(&self, operation: Location) -> GlobalLedgerError {
        let detail = self.deferred.lock().ok().and_then(|deferred| {
            deferred.first().map(|oldest| {
                format!(
                    "{} unconfirmed; oldest {:?} accepted {:?} ago",
                    deferred.len(),
                    oldest.event_type,
                    oldest.enqueued_at.elapsed()
                )
            })
        });
        GlobalLedgerError {
            code: LedgerCode::DeferredAppendUnconfirmed.as_str(),
            operation: operation.as_str(),
            detail,
            terminal: true,
            rolled_back_work: None,
            io_kind: None,
            write_failure: None,
            values: None,
        }
    }

    /// Reconciles one already-admitted scheduled-policy outcome from ledger facts.
    ///
    /// This is deliberately the only recovery entry: callers can provide policy outcome
    /// semantics, but cannot provide links, raw identifiers, cleanup reasons, or event drafts.
    ///
    /// Incident 12-27 (`contracts/ledger-store.md`, "The records of a settlement"):
    /// `intent_sequence` is the sequence of the decision's dispatch intent, as the caller's dispatch
    /// journal holds it; the decision's records are read from it on, so the settlement does not
    /// read the history before its dispatch. Without it they are read from the whole history. The
    /// settlement writes, so its caller waits for it as for an append.
    pub fn reconcile_scheduled_policy_settlement(
        &self,
        execution: PolicyExecutionEventData,
        intent_sequence: Option<u64>,
    ) -> GlobalLedgerResult<PersistedEvent> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ReconcileScheduledPolicySettlement.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::ReconcileScheduledPolicySettlement {
                execution: Box::new(execution),
                intent_sequence,
                response,
            },
            LedgerLocation::ReconcileScheduledPolicySettlement.location(),
        )?;
        self.receive_written(
            receiver,
            LedgerLocation::ReconcileScheduledPolicySettlement.location(),
        )?
    }

    pub fn query(&self, query: EventQuery) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        query.validate().map_err(|error| {
            GlobalLedgerError::request(error.code(), LedgerLocation::QueryEvents.location())
        })?;
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::QueryEvents.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::Query { query, response },
            LedgerLocation::QueryEvents.location(),
        )?;
        self.receive_reply(receiver, LedgerLocation::QueryEvents.location())?
    }

    /// #411 A51, tests: queues one `Query` and returns its reply channel without waiting for
    /// the writer, so a test can hold the writer inside it and close the ledger meanwhile.
    #[cfg(test)]
    pub(crate) fn query_unawaited_for_test(
        &self,
        query: EventQuery,
    ) -> GlobalLedgerResult<Receiver<GlobalLedgerResult<Vec<PersistedEvent>>>> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::QueryEvents.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::Query { query, response },
            LedgerLocation::QueryEvents.location(),
        )?;
        Ok(receiver)
    }

    /// #422 QR-1, tests: the writer holds `count` new capture frame objects, as if records had
    /// named them (none of them proven); their ids, in the writer's order.
    #[cfg(test)]
    pub(crate) fn seed_frame_objects_for_test(
        &self,
        count: usize,
    ) -> GlobalLedgerResult<Vec<actingcommand_contract::ArtifactId>> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::FrameRetentionLiveObjects.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::TestSeedFrameObjects { count, response },
            LedgerLocation::FrameRetentionLiveObjects.location(),
        )?;
        receive_response(
            receiver,
            LedgerLocation::FrameRetentionLiveObjects.location(),
            self.reply_timeout,
        )
    }

    pub fn query_page(
        &self,
        query: EventQuery,
        after_sequence: u64,
        through_sequence: u64,
        page_events: usize,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        query.validate().map_err(|error| {
            GlobalLedgerError::request(error.code(), LedgerLocation::QueryEventPage.location())
        })?;
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::QueryEventPage.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::QueryPage {
                query,
                after_sequence,
                through_sequence,
                page_events,
                response,
            },
            LedgerLocation::QueryEventPage.location(),
        )?;
        self.receive_reply(receiver, LedgerLocation::QueryEventPage.location())?
    }

    /// Workflow #422 LN-2 (`contracts/ledger-observer.md` §11.5 steps 1–3): the tagged keys whose
    /// `state` row key starts with one of `prefixes`, each with its latest record, read by the
    /// index row's sequence and checked against the row; a row that disagrees with its record is
    /// the fatal `ledger_tag_index_mismatch`. The read is index rows plus as many point reads, and a few
    /// more for a fact whose latest record is a `fact.invalidated`, whatever the ledger's length.
    /// Workflow #285: of such a fact it also has the newer reading that record stands after, if there is
    /// one ([`LedgerTaggedState::overtaken`]).
    ///
    /// Since 0.12.206 the first one of an opened ledger has no work budget. It is its start's load of
    /// the facts, made before anything else waits for the writer, and a slow disk makes that late, not
    /// failed; that it is past the budget is said while it goes on
    /// ([`LedgerFailurePlan::with_read_overrun_report`]), whether it fails later or not, and how long it
    /// took in the end is [`LedgerTaggedState::overrun`]. Every later one of that ledger stops at the
    /// budget (`ledger_read_budget_exceeded`), so a running Runtime has none without it.
    pub fn tagged_state(&self, prefixes: &[&str]) -> GlobalLedgerResult<LedgerTaggedState> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::LedgerIndexRows.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::TaggedState {
                prefixes: prefixes.iter().map(|prefix| (*prefix).to_owned()).collect(),
                response,
            },
            LedgerLocation::LedgerIndexRows.location(),
        )?;
        self.receive_reply(receiver, LedgerLocation::LedgerIndexRows.location())?
    }

    /// #422 LN-7c C (`rd-1026/ln7c/final-query.md` §4): whether the ledger holds the capture
    /// frame an evidence read confirmation names (its `artifact.verified` record of a
    /// `capture.frame` artifact, by the `artifact_id` index), or for a run at least one such
    /// record linked to it (by the run's link index). Read on the writer's queue, a page at a
    /// time within the read budget; a read the budget stopped is `ledger_read_budget_exceeded`.
    pub fn evidence_target_known(&self, target: LedgerEvidenceTarget) -> GlobalLedgerResult<bool> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::QueryEvents.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::EvidenceTarget { target, response },
            LedgerLocation::QueryEvents.location(),
        )?;
        receive_response(
            receiver,
            LedgerLocation::QueryEvents.location(),
            self.reply_timeout,
        )?
    }

    /// #419 LN-WS-F (R2): the records through `through_sequence` that carry one of `artifacts`, in
    /// ledger order, selected by the `artifact_id` index of `ledger_artifacts`: the read follows
    /// those artifacts' records (an artifact's `artifact.created` and `artifact.verified`, say),
    /// never the history of their event types. Read on the writer's queue, a page at a time
    /// within the read budget; a read the budget stopped is `ledger_read_budget_exceeded`. No
    /// artifact reads no record.
    pub fn artifact_records(
        &self,
        artifacts: std::collections::BTreeSet<actingcommand_contract::ArtifactId>,
        through_sequence: u64,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::QueryEvents.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::ArtifactRecords {
                artifacts,
                through_sequence,
                response,
            },
            LedgerLocation::QueryEvents.location(),
        )?;
        receive_response(
            receiver,
            LedgerLocation::QueryEvents.location(),
            self.reply_timeout,
        )?
    }

    /// Workflow #485 START-1 (`contracts/ledger-store.md`, "The runs of a range"; register
    /// §1.489): the runs that have a record with a sequence after `after` through `through`, each
    /// with the sequence of its first record there, in that order. They are read from the link
    /// rows alone (the run link of each row of the range); no record is read or authenticated. One
    /// writer command reads one span of `ledger_observer.history_scan_rows` sequences, and the
    /// spans follow each other until `through` (or the ledger's head) is reached.
    pub fn run_starts_between(
        &self,
        after: u64,
        through: u64,
    ) -> GlobalLedgerResult<Vec<LedgerRunStart>> {
        let mut starts = Vec::new();
        let mut known = std::collections::BTreeSet::new();
        let mut cursor = after;
        while cursor < through {
            let (response, receiver) = mpsc::sync_channel(1);
            let sender = self.sender.as_ref().ok_or_else(|| {
                GlobalLedgerError::fatal(
                    LedgerCode::WriterUnavailable.code(),
                    LedgerLocation::QueryEvents.location(),
                )
            })?;
            send_command(
                sender,
                WriterCommand::RunStarts {
                    after: cursor,
                    through,
                    response,
                },
                LedgerLocation::QueryEvents.location(),
            )?;
            let (span, ended) =
                self.receive_reply(receiver, LedgerLocation::QueryEvents.location())??;
            starts.extend(span.into_iter().filter(|start| known.insert(start.run_id)));
            if ended <= cursor {
                break;
            }
            cursor = ended;
        }
        Ok(starts)
    }

    pub fn project_view_page(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        request: RuntimeEventQueryPageRequest,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        self.project_view_page_observed(query, profile, request)?.0
    }

    /// Workflow #468 S4a (`contracts/global-ledger-query.md`, "QueryRuns by the run index"): one
    /// `QueryRuns` page, read by the reader pool in one read transaction at the point the writer
    /// published last (a later page at its cursor's snapshot): the run index chooses the runs and
    /// each run's own records give its row; the coverage says how far the index reaches. A
    /// request the contract refuses is `invalid_query_runs` naming the member, as is a cursor
    /// whose snapshot is past the point's head; a run whose records are no one run's status is
    /// `ledger_run_inconsistent`. A ledger whose reader pool does not run (no failure plan, a pool
    /// that could not open or whose readers all ended) answers `writer_unavailable`, not fatal:
    /// the writer never reads these pages. Does not enqueue a writer command.
    pub fn query_runs(
        &self,
        request: actingcommand_contract::QueryRunsRequest,
    ) -> GlobalLedgerResult<actingcommand_contract::QueryRunsPage> {
        self.query_runs_page(request, None)
    }

    /// Workflow #468 S4b: [`Self::query_runs`] for the Runtime's `QueryRuns` request, which bounds
    /// the rows of the run index a page holds in memory: in the page's read transaction, before
    /// any row is read, the rows from the window's first record (or the index's start, when
    /// later) through the page's snapshot, on the request's instance with the dispatch intents of
    /// no instance or on every instance, are counted, and more than `max_window_rows` refuses the
    /// page whole, `query_runs_window_too_wide` (`rows=` and `limit=` in its detail), not fatal.
    /// A page the index cannot answer (`unavailable`) counts none. The bound is the caller's.
    /// Workflow #468 S4c (the coordinator's ruling of 12-20): with `task_prefix` or
    /// `package_prefix`, on an index that starts at 1, the rows of the key index whose key starts
    /// with the prefix are counted too, each count up to the bound plus one, and the page reads by
    /// the fewer; only a page both counts of which are past the bound is refused (`key_rows=` in
    /// its detail too).
    pub fn query_runs_within(
        &self,
        request: actingcommand_contract::QueryRunsRequest,
        max_window_rows: u64,
    ) -> GlobalLedgerResult<actingcommand_contract::QueryRunsPage> {
        self.query_runs_page(request, Some(max_window_rows))
    }

    /// One `QueryRuns` page, its window's rows bounded by `max_window_rows` when given.
    fn query_runs_page(
        &self,
        request: actingcommand_contract::QueryRunsRequest,
        max_window_rows: Option<u64>,
    ) -> GlobalLedgerResult<actingcommand_contract::QueryRunsPage> {
        let operation = LedgerLocation::QueryLedgerRuns.location();
        request.validate().map_err(|invalid| {
            GlobalLedgerError::request(invalid.code(), operation)
                .with_detail(format!("member={}", invalid.member()))
        })?;
        let Some(pool) = self.reader_pool.as_ref().filter(|pool| pool.serving()) else {
            return Err(GlobalLedgerError::request(
                LedgerCode::WriterUnavailable.code(),
                operation,
            ));
        };
        if self.writer.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                operation,
            ));
        }
        let receiver = pool.submit_runs(request, max_window_rows, self.reply_timeout)?;
        reader_pool::ReaderPool::receive_runs(&receiver, self.reply_timeout)?
    }

    /// #411 A51, tests: [`Self::project_view_page`] with the read's observation (its selection's
    /// work among it).
    #[cfg(test)]
    pub(crate) fn project_view_page_with_observation(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        request: RuntimeEventQueryPageRequest,
    ) -> GlobalLedgerResult<(RuntimeEventQueryPage, Option<LedgerProjectViewObservation>)> {
        let (page, observation) = self.project_view_page_observed(query, profile, request)?;
        Ok((page?, observation))
    }

    /// #422 QR-1, tests: the page read on the writer thread even when the reader pool runs, the
    /// page a pool's page is compared with.
    #[cfg(test)]
    pub(crate) fn project_view_page_on_writer_for_test(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        request: RuntimeEventQueryPageRequest,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        self.project_view_page_on_writer(query, profile, request)?.0
    }

    /// #422 RB-1, tests: waits at most `wait` for the reader pool's build of its Lab relations to
    /// end: `Some(Some(through))` once built (the index's end now), `Some(None)` when it ended
    /// without them or none runs, `None` while it runs or for a ledger without a pool.
    #[cfg(test)]
    pub(crate) fn lab_relations_settled_for_test(&self, wait: Duration) -> Option<Option<u64>> {
        self.reader_pool
            .as_ref()
            .and_then(|pool| pool.lab_relations_settled_for_test(wait))
    }

    fn project_view_page_observed(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        request: RuntimeEventQueryPageRequest,
    ) -> GlobalLedgerResult<ProjectViewReply> {
        query.validate().map_err(|error| {
            GlobalLedgerError::request(
                error.code(),
                LedgerLocation::ProjectLedgerViewPage.location(),
            )
        })?;
        request.validate().map_err(|error| {
            GlobalLedgerError::request(
                error.code(),
                LedgerLocation::ProjectLedgerViewPage.location(),
            )
        })?;
        // #422 QR-1: the reader pool reads the page off the writer thread, at the writer's last
        // committed point; a writer that ended answers no page, as when it read them itself.
        // Fix 1 (review L-6): once no reader of the pool is left (said as a warning), the writer
        // reads the page, as before the pool.
        if let Some(pool) = self.reader_pool.as_ref().filter(|pool| pool.serving()) {
            if self.writer.as_ref().is_none_or(JoinHandle::is_finished) {
                return Err(GlobalLedgerError::fatal(
                    LedgerCode::WriterUnavailable.code(),
                    LedgerLocation::ProjectLedgerViewPage.location(),
                ));
            }
            let receiver = pool.submit(query, profile, request, self.reply_timeout)?;
            return reader_pool::ReaderPool::receive(&receiver, self.reply_timeout);
        }
        self.project_view_page_on_writer(query, profile, request)
    }

    /// The page read on the writer thread: a ledger without a reader pool or (#422 QR-1 fix 1)
    /// whose readers all ended, and tests comparing the pool's pages with the writer's.
    fn project_view_page_on_writer(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        request: RuntimeEventQueryPageRequest,
    ) -> GlobalLedgerResult<ProjectViewReply> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ProjectLedgerViewPage.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::ProjectViewPage {
                query,
                profile,
                request,
                response,
            },
            LedgerLocation::ProjectLedgerViewPage.location(),
        )?;
        receive_response(
            receiver,
            LedgerLocation::ProjectLedgerViewPage.location(),
            self.reply_timeout,
        )
    }

    pub fn project_scheduling_outcomes(
        &self,
        expected: SchedulingOutcomeIdentity,
        through_sequence: u64,
    ) -> GlobalLedgerResult<SchedulingOutcomeProjection> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ProjectSchedulingOutcomes.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::ProjectSchedulingOutcomes {
                expected: Box::new(expected),
                through_sequence,
                response,
            },
            LedgerLocation::ProjectSchedulingOutcomes.location(),
        )?;
        self.receive_reply(
            receiver,
            LedgerLocation::ProjectSchedulingOutcomes.location(),
        )?
    }

    pub fn latest_sequence(&self) -> GlobalLedgerResult<u64> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::LatestSequence.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::LatestSequence { response },
            LedgerLocation::LatestSequence.location(),
        )?;
        self.receive_reply(receiver, LedgerLocation::LatestSequence.location())?
    }

    pub fn subscribe(&self, cursor: SubscriptionCursor) -> GlobalLedgerResult<LedgerSubscription> {
        self.subscribe_with_options(cursor, SubscriptionOptions::default())
    }

    pub fn subscribe_with_options(
        &self,
        cursor: SubscriptionCursor,
        options: SubscriptionOptions,
    ) -> GlobalLedgerResult<LedgerSubscription> {
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::SubscribeEvents.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::Subscribe { cursor, response },
            LedgerLocation::SubscribeEvents.location(),
        )?;
        let registration = receive_response(
            receiver,
            LedgerLocation::SubscribeEvents.location(),
            self.reply_timeout,
        )??;
        Ok(LedgerSubscription {
            sender: sender.clone(),
            replay: VecDeque::new(),
            replay_fetch_after_sequence: cursor.after_sequence,
            last_delivered_sequence: cursor.after_sequence,
            replay_through_sequence: registration.replay_through_sequence,
            replay_page_events: options.replay_page_events,
            reply_timeout: self.reply_timeout,
            live: registration.live,
            terminal: registration.terminal,
            terminal_error: None,
            liveness: Some(registration.liveness),
        })
    }

    pub fn project(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
    ) -> GlobalLedgerResult<Vec<ProjectedEvent>> {
        query.validate().map_err(|error| {
            GlobalLedgerError::request(error.code(), LedgerLocation::ProjectEvents.location())
        })?;
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ProjectEvents.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::Project {
                query,
                profile,
                response,
            },
            LedgerLocation::ProjectEvents.location(),
        )?;
        receive_response(
            receiver,
            LedgerLocation::ProjectEvents.location(),
            self.reply_timeout,
        )?
    }

    pub fn project_page(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        after_sequence: u64,
        through_sequence: u64,
        page_events: usize,
    ) -> GlobalLedgerResult<Vec<ProjectedEvent>> {
        query.validate().map_err(|error| {
            GlobalLedgerError::request(error.code(), LedgerLocation::ProjectEventPage.location())
        })?;
        let (response, receiver) = mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterUnavailable.code(),
                LedgerLocation::ProjectEventPage.location(),
            )
        })?;
        send_command(
            sender,
            WriterCommand::ProjectPage {
                query,
                profile,
                after_sequence,
                through_sequence,
                page_events,
                response,
            },
            LedgerLocation::ProjectEventPage.location(),
        )?;
        receive_response(
            receiver,
            LedgerLocation::ProjectEventPage.location(),
            self.reply_timeout,
        )?
    }

    pub fn close(mut self) -> GlobalLedgerResult<()> {
        self.shutdown()
    }

    /// [`Self::close`] for the Runtime, with the scrub warnings and the write-ahead log's reports
    /// nobody took ([`Self::take_storage_reports`]), the close's own part included: a copy that
    /// does not end within the close bound is left behind (`ledger_close_timeout`, its `stage`
    /// `ledger_wal_checkpoint`). That fails no close: every record is in the log.
    pub fn close_reporting(mut self) -> (GlobalLedgerResult<()>, Vec<LedgerStorageReport>) {
        let closed = self.shutdown();
        (closed, std::mem::take(&mut self.closing_reports))
    }

    fn shutdown(&mut self) -> GlobalLedgerResult<()> {
        // #422 QR-1: the reader pool takes no page any more; a page in progress is interrupted.
        if let Some(mut pool) = self.reader_pool.take() {
            pool.close();
        }
        // Workflow #468 S2a: the run index's fill is told to stop here; it stops within one page
        // and writes no more. It is joined after the writer.
        let run_facts = self.run_facts.take();
        if let Some(run_facts) = &run_facts {
            run_facts.stop();
        }
        // LN-9 (#422): the scrub stops first, within one chunk, so it never holds the close.
        let scrub = self
            .scrub
            .take()
            .map_or(Ok(()), |scrub| scrub.finish(&mut self.closing_reports));
        // Workflow #383 AO-2 (§8.2): from here the close record is the epoch's last record; the
        // segment edges the close drain crosses are not reported after it.
        self.queue.begin_close();
        // Incident 12-27: a probe that found the writer stuck is writing the dump. One not done
        // within the close bound is left, and looked at again once the writer was waited for.
        let probe = self.probe.take().map(|probe| {
            probe.stop();
            let late_from_ms = self
                .await_probe(&probe, (self.clock)())
                .is_err()
                .then(|| (self.clock)());
            (probe, late_from_ms)
        });
        // What ends after the writer, the run index's fill (Workflow #468 S2a) and since 0.12.193
        // the log's background copy, has what the writer and the rest of a dump left of one bound
        // from here. The writer's own bound starts no earlier, so these two never make the close
        // longer, and the probe's wait, which is over by now, takes nothing from them.
        let bound = (run_facts.is_some() || self.wal.is_some())
            .then(|| CloseBound::starting(self.close_timeout, Arc::clone(&self.clock)));
        let writer = self.shutdown_writer();
        let probe = probe.map_or(Ok(()), |(probe, late_from_ms)| {
            if let Some(late_from_ms) = late_from_ms {
                self.await_probe(&probe, late_from_ms)?;
            }
            probe.finish()
        });
        // Workflow #468 S2a: a fill still waiting for the writer's shared connection once the
        // bound is spent (a writer whose commit did not end) is left behind; once it has the
        // connection it sees the stop and writes nothing.
        if let Some((run_facts, bound)) = run_facts.zip(bound.as_ref()) {
            run_facts.join(bound.left());
        }
        // Since 0.12.193: the log's copy ends after the writer, so the close's own commits make
        // none either; it is interrupted at its next page. What is left in the log is copied by
        // the last connection that closes, as before. A copy that does not end (its disk does not
        // answer) is left behind once the bound is spent, so that the process can end and the
        // watchdog can start it again: the log stays, and the next start copies it.
        if let Some((wal, bound)) = self.wal.take().zip(bound.as_ref()) {
            self.closing_reports.extend(wal.finish(bound));
        }
        // Workflow #383 AO-2: the spill thread stops after the writer drained the queue; then
        // the queue lets go of the writer's queue and wakes any waiter of the barrier. Incident
        // 12-27: a close that left the probe or the writer behind leaves the spill thread too: a
        // spill that does not end can be what holds them.
        let left_behind = |ended: &GlobalLedgerResult<()>| {
            ended
                .as_ref()
                .is_err_and(|error| error.code == LedgerCode::LedgerCloseTimeout.as_str())
        };
        let (writer_left, probe_left) = (left_behind(&writer), left_behind(&probe));
        let spill = match self.spill.take() {
            Some(spill) if writer_left || probe_left => {
                spill.leave();
                Ok(())
            }
            Some(spill) => spill.finish(),
            None => Ok(()),
        };
        self.queue.disconnect();
        self.queue.close();
        // What was left behind comes first, as in `shutdown_writer`: the rest follows from it. The
        // replies of the deferred appends, say, come only once the dump is done, so a writer that
        // ended before it ends the close as unconfirmed; the timeout names that in its detail.
        let ended = if probe_left && !writer_left {
            probe.map_err(|left| left.with_close_result(writer))
        } else {
            writer.and(probe)
        };
        let closed = ended.and(spill);
        match scrub {
            Ok(()) => closed,
            Err(finding) => Err(finding.scrub_at_close(closed)),
        }
    }

    /// Incident 12-27 (`contracts/ledger-observer.md` §8.2): the end of a probe told to look no more
    /// is awaited at most the close bound from `started_ms`: one that found the writer stuck writes
    /// the dump, and what holds the writer (a spill, the disk) can hold the dump too. The close
    /// waits for it before the writer, and again for what the writer left of the same bound: a
    /// writer that went on after all ends at once, and the process must not end over a slow dump
    /// while there is time left. A probe still not done is left behind, as a writer is, and the
    /// close ends with `ledger_close_timeout` naming the dump: a probe told to look no more is at
    /// nothing else.
    fn await_probe(&self, probe: &WriteProbe, started_ms: u64) -> GlobalLedgerResult<()> {
        let dump = LedgerLocation::WriteLedgerDump.location();
        self.await_close(
            started_ms,
            |now_ms| Some((dump, now_ms.saturating_sub(started_ms))),
            |wait| {
                if probe.thread.is_finished() {
                    return Some(());
                }
                thread::sleep(wait);
                None
            },
        )
    }

    fn shutdown_writer(&mut self) -> GlobalLedgerResult<()> {
        let Some(writer) = self.writer.take() else {
            return Ok(());
        };
        let Some(sender) = self.sender.take() else {
            return writer.join().map_err(|_| {
                GlobalLedgerError::fatal(
                    LedgerCode::WriterPanicked.code(),
                    LedgerLocation::JoinWriter.location(),
                )
            })?;
        };
        // Workflow #383 AO-2 (§8.2): the writer drains the capture queue, the dump segment
        // first, before it closes the ledger; the drain takes as long as the queue holds, so the
        // reply is awaited without the reply limit (a stalled attempt is the probe's to stop).
        // #411 A51 (R4): but the shutdown's place in a full queue, its reply and the writer's
        // end are awaited at most the close bound together, on the writer's clock: a writer
        // still busy then (a read, or a drain, that does not end) is left behind and the close
        // ends with `ledger_close_timeout`, so the process can end and the watchdog can start
        // it again. Incident 12-27: the replies of the deferred appends are awaited within the
        // same bound, and not at most the reply limit: a writer busy for longer than that limit
        // writes them all the same.
        let started_ms = (self.clock)();
        // Deferred appends are confirmed before the writer is asked to stop. That wait ends at the
        // bound, or once the writer ended, which answers nothing after that; the writer is asked to
        // stop all the same, and each way out below says what became of the replies
        // (`deferred_at_close`).
        let mut refused = None;
        let _ = self.await_writer(started_ms, |wait| {
            let ended = writer.is_finished();
            let wait = if ended { Duration::ZERO } else { wait };
            (self.deferred_answered(wait, &mut refused) || ended).then_some(())
        });
        let (response, receiver) = mpsc::sync_channel(1);
        let mut pending = Some(WriterCommand::Shutdown { response });
        let send_result = match self.await_writer(started_ms, |wait| {
            let Some(command) = pending.take() else {
                return Some(Ok(()));
            };
            match sender.try_send(command) {
                Ok(()) => Some(Ok(())),
                Err(TrySendError::Full(command)) => {
                    pending = Some(command);
                    thread::sleep(wait);
                    None
                }
                Err(TrySendError::Disconnected(_)) => Some(Err(GlobalLedgerError::fatal(
                    LedgerCode::WriterUnavailable.code(),
                    LedgerLocation::ShutdownWriter.location(),
                ))),
            }
        }) {
            Ok(sent) => sent,
            Err(timed_out) => {
                return Err(timed_out.with_close_result(self.deferred_at_close(refused)));
            }
        };
        drop(sender);
        let response_result = match send_result {
            Ok(()) => {
                match self.await_writer(started_ms, |wait| match receiver.recv_timeout(wait) {
                    Ok(reply) => Some(reply),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        Some(Err(GlobalLedgerError::fatal(
                            LedgerCode::WriterUnavailable.code(),
                            LedgerLocation::ShutdownWriter.location(),
                        )))
                    }
                }) {
                    Ok(reply) => reply,
                    Err(timed_out) => {
                        return Err(timed_out.with_close_result(self.deferred_at_close(refused)));
                    }
                }
            }
            Err(error) => Err(error),
        };
        if let Err(timed_out) = self.await_writer(started_ms, |wait| {
            if writer.is_finished() {
                Some(())
            } else {
                thread::sleep(wait);
                None
            }
        }) {
            let deferred_result = self.deferred_at_close(refused);
            return Err(timed_out.with_close_result(deferred_result.and(response_result)));
        }
        let join_result = writer.join().map_err(|_| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterPanicked.code(),
                LedgerLocation::JoinWriter.location(),
            )
        })?;
        self.deferred_at_close(refused)
            .and(response_result)
            .and(join_result)
    }

    /// Whether every deferred append has its reply, those that have none yet waited for at most
    /// `wait`. `refused` keeps the first failed reply the close met.
    fn deferred_answered(&self, wait: Duration, refused: &mut Option<GlobalLedgerError>) -> bool {
        let (failed, answered) = match self.confirm_deferred(wait) {
            Ok(summary) => (summary.failed.into_iter().next(), summary.pending == 0),
            Err(error) => (Some(error), true),
        };
        if refused.is_none() {
            *refused = failed;
        }
        answered
    }

    /// What became of the deferred appends as the close ends, the replies that came since the wait
    /// for them included: a failed reply (`refused`, the first the close met) fails the close with
    /// that error, and a reply still missing is fatal, never dropped.
    fn deferred_at_close(&self, mut refused: Option<GlobalLedgerError>) -> GlobalLedgerResult<()> {
        let answered = self.deferred_answered(Duration::ZERO, &mut refused);
        match refused {
            Some(first) => Err(first),
            None if answered => Ok(()),
            None => Err(self.deferred_unconfirmed(LedgerLocation::ShutdownWriter.location())),
        }
    }

    /// #411 A51 (R4): [`Self::await_close`] on the writer, naming what it is doing.
    fn await_writer<T>(
        &self,
        started_ms: u64,
        ready: impl FnMut(Duration) -> Option<T>,
    ) -> GlobalLedgerResult<T> {
        self.await_close(started_ms, |now_ms| self.writer_work.at(now_ms), ready)
    }

    /// #411 A51 (R4): polls `ready` every `CLOSE_POLL` until it answers, without a bound when
    /// the ledger has no close bound; with one, at most the bound on the writer's clock from
    /// `started_ms`, after which the close is `ledger_close_timeout` naming what holds it
    /// (`held_in`, asked with the clock's time: the operation and how long it has taken).
    fn await_close<T>(
        &self,
        started_ms: u64,
        held_in: impl Fn(u64) -> Option<(Location, u64)>,
        ready: impl FnMut(Duration) -> Option<T>,
    ) -> GlobalLedgerResult<T> {
        CloseBound {
            timeout: self.close_timeout,
            clock: Arc::clone(&self.clock),
            started_ms,
        }
        .wait(ready)
        .map_err(|spent| GlobalLedgerError::close_timed_out(spent.timeout, held_in(spent.now_ms)))
    }
}

/// #411 A51 (R4): the close bound (`ledger_observer.close_timeout_ms`), counted on the writer's
/// clock from `started_ms`; without a `timeout` the close waits as long as it takes.
struct CloseBound {
    timeout: Option<Duration>,
    clock: LedgerMonotonicClock,
    started_ms: u64,
}

/// The close bound passed: its length, and the writer's clock then.
struct CloseBoundSpent {
    timeout: Duration,
    now_ms: u64,
}

impl CloseBound {
    /// The bound from now on.
    fn starting(timeout: Option<Duration>, clock: LedgerMonotonicClock) -> Self {
        let started_ms = timeout.map_or(0, |_| clock());
        Self {
            timeout,
            clock,
            started_ms,
        }
    }

    /// Workflow #468 S2a: what is left of it; none without a timeout.
    fn left(&self) -> Option<Duration> {
        let timeout = self.timeout?;
        let spent = (self.clock)().saturating_sub(self.started_ms);
        Some(timeout.saturating_sub(Duration::from_millis(spent)))
    }

    /// Polls `ready` every `CLOSE_POLL` until it answers or the bound is spent; `ready` is asked
    /// before the clock, so what is there is found however late it is.
    fn wait<T>(&self, mut ready: impl FnMut(Duration) -> Option<T>) -> Result<T, CloseBoundSpent> {
        loop {
            if let Some(answer) = ready(CLOSE_POLL) {
                return Ok(answer);
            }
            if let Some(timeout) = self.timeout {
                let now_ms = (self.clock)();
                let bound_ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
                if now_ms.saturating_sub(self.started_ms) >= bound_ms {
                    return Err(CloseBoundSpent { timeout, now_ms });
                }
            }
        }
    }
}

pub fn project_subscription_event(
    event: &PersistedEvent,
    query: &EventQuery,
    profile: ProjectionProfile,
) -> Option<ProjectedEvent> {
    projection::project_if_matches(event, query, profile)
}

fn join_cancelled_writer(writer: JoinHandle<GlobalLedgerResult<()>>) -> GlobalLedgerResult<()> {
    match writer.join() {
        Ok(Err(error)) if error.code() == LedgerCode::WriterStartCancelled.as_str() => Ok(()),
        Ok(Ok(())) => Err(GlobalLedgerError::fatal(
            LedgerCode::WriterUnavailable.code(),
            LedgerLocation::JoinCancelledWriter.location(),
        )),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(GlobalLedgerError::fatal(
            LedgerCode::WriterPanicked.code(),
            LedgerLocation::JoinCancelledWriter.location(),
        )),
    }
}

impl Drop for GlobalLedger {
    fn drop(&mut self) {
        if self.writer.is_none() {
            return;
        }
        if let Err(error) = self.shutdown()
            && !thread::panicking()
        {
            panic!("{error}");
        }
    }
}

/// The writer thread, also the flush thread of the capture queue (Workflow #383 AO-2,
/// `contracts/ledger-observer.md` §8.1). Workflow #383 AO-1 (§9.2): when a write gave up (its
/// attempts used up, or an integrity or format failure), the writer seals itself, answers every
/// queued command, writes the dump (AO-2: through the capture queue, which holds the batch in
/// flight and the memory segment) and the failure plan's sink stops the Runtime.
fn writer_loop<S: LedgerStore>(
    store: S,
    receiver: &Mutex<Receiver<WriterCommand>>,
    subscription_capacity: usize,
    failure: Option<&write_failure::WriteFailureState>,
    queue: &capture::CaptureQueue,
    context: &WriterContext,
) -> GlobalLedgerResult<()> {
    let result = writer_commands(
        store,
        receiver,
        subscription_capacity,
        failure,
        queue,
        context,
    );
    if result.is_err()
        && let Some(failure) = failure
    {
        if let Some(stop) = failure.take_give_up()
            && let Some(held) = failure.seal()
        {
            queue.seal_and_dump(held, Vec::new(), &stop, false);
        }
        if failure.is_sealed() {
            refuse_queued(receiver, &write_failure::sealed_error());
        }
    }
    queue.close();
    result
}

/// Workflow #383 AO-2 (§8.1): the flush. Every record captured before the writer looked is
/// committed, batch by batch in capture order: the replies of the direct appends are sent, the
/// committed records reach the live subscribers and the flush's findings are captured in turn.
/// Returns the work's observation when there was work; a write that gave up ends the writer.
/// Incident 12-27 (§9.1): each batch, and the wait for it before, is a thing of its own in the
/// writer's hand, so a long drain that moves is not a stuck one; what the wait for a batch can
/// stick in is the spill thread and its file.
fn flush_captured<S: LedgerStore>(
    store: &mut S,
    queue: &capture::CaptureQueue,
    subscribers: &mut Vec<ActiveSubscription>,
    previous_writer_work: LedgerWriterWorkObservation,
    context: &WriterContext,
) -> GlobalLedgerResult<Option<LedgerWriterWorkObservation>> {
    let through = queue.begin_drain();
    let started = Instant::now();
    let mut flushed = false;
    loop {
        context.enter(LedgerLocation::LedgerSpillRecords);
        let Some(mut batch) = queue.take_batch(through)? else {
            break;
        };
        context.enter(LedgerLocation::LedgerFlushCaptured);
        flushed = true;
        for captured in &mut batch {
            if let Some(reply) = &mut captured.reply {
                reply.received(previous_writer_work);
            }
        }
        let report = store.commit_captured(batch, queue.identifiers());
        // #422 QR-1: the committed point reaches the reader pool before any append of the batch
        // is answered, so a caller reads what it was told is committed. A batch that ended the
        // writer publishes nothing: the point stays the last commit's. Its replies are still sent
        // (fix 1, review L-2), and an earlier record of the batch can be `Ok`, so until the writer
        // thread has ended a caller told `Ok` may read a page without that record. The Runtime
        // goes fatal anyway: the writer ended.
        if report.terminal.is_none() {
            context.publish(&*store);
        }
        for finding in report.findings {
            queue.capture_finding(finding);
        }
        queue.finish(&report.done);
        for (reply, result) in report.replies {
            let _ = reply.send(result);
        }
        for event in &report.committed {
            deliver_live_event(subscribers, event);
        }
        if let Some(error) = report.terminal {
            notify_terminal_failure(subscribers, error.clone());
            return Err(error);
        }
    }
    if !flushed {
        return Ok(None);
    }
    // The flush is the writer's append work; the next append's observation names it.
    let mut work = LedgerWriterWorkObservation {
        command: Some(LedgerWriterCommandKind::Append),
        ..LedgerWriterWorkObservation::default()
    };
    work.processing.begin(started);
    work.processing.finish(Instant::now(), true);
    Ok(Some(work))
}

/// Workflow #383 AO-2 (§8.2): the close drain. The queue is flushed until nothing is left: the
/// dump segment, the memory segment and the findings the flush itself captured.
fn drain_captured<S: LedgerStore>(
    store: &mut S,
    queue: &capture::CaptureQueue,
    subscribers: &mut Vec<ActiveSubscription>,
    previous_writer_work: LedgerWriterWorkObservation,
    context: &WriterContext,
) -> GlobalLedgerResult<()> {
    let mut previous = previous_writer_work;
    loop {
        if let Some(work) = flush_captured(store, queue, subscribers, previous, context)? {
            previous = work;
        }
        if !queue.pending() {
            return Ok(());
        }
    }
}

/// #411 A51: the operation of one writer command, which a close that waits too long names.
fn command_operation(command: &WriterCommand) -> Location {
    match command {
        WriterCommand::ReconcilePriorEpochCloses { .. } => {
            LedgerLocation::ReconcilePriorEpochCloses.location()
        }
        WriterCommand::ReleaseLabPin { .. } => {
            actingcommand_contract::codes::ContractLocation::ReleaseLabPin.location()
        }
        WriterCommand::ResolveArtifact { .. } => LedgerLocation::ResolveLedgerArtifact.location(),
        WriterCommand::RetentionCandidates { .. } => LedgerLocation::RetentionCandidates.location(),
        WriterCommand::RetainLiveFrames { .. } => {
            LedgerLocation::FrameRetentionLiveObjects.location()
        }
        WriterCommand::AdmitArtifactEviction { .. } => {
            LedgerLocation::AdmitArtifactEviction.location()
        }
        WriterCommand::FinishArtifactEviction { .. } => {
            LedgerLocation::FinishArtifactEviction.location()
        }
        WriterCommand::Flush => LedgerLocation::LedgerFlushCaptured.location(),
        WriterCommand::CommittedSequence { .. } | WriterCommand::LatestSequence { .. } => {
            LedgerLocation::LatestSequence.location()
        }
        WriterCommand::ReconcileScheduledPolicySettlement { .. } => {
            LedgerLocation::ReconcileScheduledPolicySettlement.location()
        }
        WriterCommand::Query { .. } => LedgerLocation::QueryEvents.location(),
        WriterCommand::QueryPage { .. } => LedgerLocation::QueryEventPage.location(),
        WriterCommand::IndexList { .. }
        | WriterCommand::IndexRecords { .. }
        | WriterCommand::TaggedState { .. } => LedgerLocation::LedgerIndexRows.location(),
        WriterCommand::EvidenceTarget { .. }
        | WriterCommand::ArtifactRecords { .. }
        | WriterCommand::RunStarts { .. } => LedgerLocation::QueryEvents.location(),
        WriterCommand::ProjectViewPage { .. } => LedgerLocation::ProjectLedgerViewPage.location(),
        WriterCommand::ProjectSchedulingOutcomes { .. } => {
            LedgerLocation::ProjectSchedulingOutcomes.location()
        }
        WriterCommand::Subscribe { .. } => LedgerLocation::SubscribeEvents.location(),
        WriterCommand::ReplayPage { .. } => LedgerLocation::ReplaySubscription.location(),
        WriterCommand::Project { .. } => LedgerLocation::ProjectEvents.location(),
        WriterCommand::ProjectPage { .. } => LedgerLocation::ProjectEventPage.location(),
        WriterCommand::Shutdown { .. } => LedgerLocation::ShutdownWriter.location(),
        #[cfg(test)]
        WriterCommand::TestTerminalFailure { .. } => LedgerLocation::CloseWriter.location(),
        #[cfg(test)]
        WriterCommand::TestSubscriberCount { .. } => LedgerLocation::SubscribeEvents.location(),
        #[cfg(test)]
        WriterCommand::TestSeedFrameObjects { .. } => {
            LedgerLocation::FrameRetentionLiveObjects.location()
        }
    }
}

/// #411 A51: the commands that only read the ledger, which the read hold of a test stops in.
#[cfg(any(test, feature = "test-hooks"))]
const fn is_read_command(command: &WriterCommand) -> bool {
    matches!(
        command,
        WriterCommand::ResolveArtifact { .. }
            | WriterCommand::RetentionCandidates { .. }
            | WriterCommand::Query { .. }
            | WriterCommand::QueryPage { .. }
            | WriterCommand::IndexList { .. }
            | WriterCommand::IndexRecords { .. }
            | WriterCommand::TaggedState { .. }
            | WriterCommand::EvidenceTarget { .. }
            | WriterCommand::ArtifactRecords { .. }
            | WriterCommand::RunStarts { .. }
            | WriterCommand::ProjectViewPage { .. }
            | WriterCommand::ProjectSchedulingOutcomes { .. }
            | WriterCommand::LatestSequence { .. }
            | WriterCommand::ReplayPage { .. }
            | WriterCommand::Project { .. }
            | WriterCommand::ProjectPage { .. }
    )
}

fn writer_commands<S: LedgerStore>(
    mut store: S,
    receiver: &Mutex<Receiver<WriterCommand>>,
    subscription_capacity: usize,
    failure: Option<&write_failure::WriteFailureState>,
    queue: &capture::CaptureQueue,
    context: &WriterContext,
) -> GlobalLedgerResult<()> {
    let mut subscribers = Vec::new();
    let mut previous_writer_work = LedgerWriterWorkObservation::default();
    let statistics = store.commit_statistics();
    // Since 0.12.206: whether the load of the tagged state a start makes is still to come
    // (`GlobalLedger::tagged_state`). The writer keeps it itself, so no caller can have it back.
    let mut start_load_due = true;
    #[cfg(any(test, feature = "test-hooks"))]
    let hook_root = store.hook_root();
    loop {
        // Workflow #383 AO-1: a writer the probe sealed takes no further command; the probe
        // answers the queue (§9.2).
        if failure.is_some_and(write_failure::WriteFailureState::is_sealed) {
            let error = write_failure::sealed_error().with_close_result(store.close());
            notify_terminal_failure(&mut subscribers, error.clone());
            return Err(error);
        }
        let next = {
            let receiver = receiver.lock().unwrap_or_else(PoisonError::into_inner);
            receiver.recv()
        };
        let Ok(command) = next else {
            break;
        };
        // Workflow #383 AO-2 (§8.1): everything captured before this command commits first, so
        // a read sees it and a later write follows it.
        if let Some(work) = flush_captured(
            &mut store,
            queue,
            &mut subscribers,
            previous_writer_work,
            context,
        )? {
            let elapsed = work
                .processing
                .finished_at
                .zip(work.processing.started_at)
                .map_or(Duration::ZERO, |(finished, started)| {
                    finished.saturating_duration_since(started)
                });
            statistics.record_writer_command(LedgerWriterCommandKind::Append, elapsed, false);
            previous_writer_work = work;
        }
        let started = Instant::now();
        let mut whole_ledger_query = false;
        let kind = match &command {
            WriterCommand::ResolveArtifact { .. } => LedgerWriterCommandKind::ResolveArtifact,
            WriterCommand::RetentionCandidates { .. } | WriterCommand::RetainLiveFrames { .. } => {
                LedgerWriterCommandKind::RetentionCandidates
            }
            WriterCommand::ReleaseLabPin { .. } => LedgerWriterCommandKind::ReleaseLabPin,
            WriterCommand::ReconcilePriorEpochCloses { .. } => {
                LedgerWriterCommandKind::ReconcilePriorEpochCloses
            }
            WriterCommand::AdmitArtifactEviction { .. } => {
                LedgerWriterCommandKind::AdmitArtifactEviction
            }
            WriterCommand::FinishArtifactEviction { .. } => {
                LedgerWriterCommandKind::FinishArtifactEviction
            }
            // Workflow #383 AO-2: a wake token's work is the flush above, the writer's append
            // work; the barrier's read of a sequence is a sequence read.
            WriterCommand::Flush => LedgerWriterCommandKind::Append,
            WriterCommand::CommittedSequence { .. } => LedgerWriterCommandKind::LatestSequence,
            WriterCommand::ReconcileScheduledPolicySettlement { .. } => {
                LedgerWriterCommandKind::ReconcileScheduledPolicySettlement
            }
            // #422 LN-7c C: the evidence target read is a read too; #419 LN-WS-F: so is the read
            // of an artifact set's records.
            // Workflow #485 START-1: so is the read of the runs of a range.
            WriterCommand::Query { .. }
            | WriterCommand::TaggedState { .. }
            | WriterCommand::EvidenceTarget { .. }
            | WriterCommand::ArtifactRecords { .. }
            | WriterCommand::RunStarts { .. } => LedgerWriterCommandKind::Query,
            WriterCommand::QueryPage { .. } => LedgerWriterCommandKind::QueryPage,
            // Workflow #422 LN-4: the index read is a read; the set of command kinds that task
            // timing records name stays closed.
            WriterCommand::IndexList { .. } | WriterCommand::IndexRecords { .. } => {
                LedgerWriterCommandKind::Query
            }
            WriterCommand::ProjectViewPage { .. } => LedgerWriterCommandKind::ProjectViewPage,
            WriterCommand::ProjectSchedulingOutcomes { .. } => {
                LedgerWriterCommandKind::ProjectSchedulingOutcomes
            }
            WriterCommand::LatestSequence { .. } => LedgerWriterCommandKind::LatestSequence,
            WriterCommand::Subscribe { .. } => LedgerWriterCommandKind::Subscribe,
            WriterCommand::ReplayPage { .. } => LedgerWriterCommandKind::ReplayPage,
            WriterCommand::Project { .. } => LedgerWriterCommandKind::Project,
            WriterCommand::ProjectPage { .. } => LedgerWriterCommandKind::ProjectPage,
            WriterCommand::Shutdown { .. } => LedgerWriterCommandKind::Shutdown,
            #[cfg(test)]
            WriterCommand::TestTerminalFailure { .. } => {
                LedgerWriterCommandKind::TestTerminalFailure
            }
            #[cfg(test)]
            WriterCommand::TestSubscriberCount { .. } => {
                LedgerWriterCommandKind::TestSubscriberCount
            }
            #[cfg(test)]
            WriterCommand::TestSeedFrameObjects { .. } => {
                LedgerWriterCommandKind::RetentionCandidates
            }
        };
        let mut command_observation = LedgerWriterWorkObservation {
            command: Some(kind),
            ..LedgerWriterWorkObservation::default()
        };
        command_observation.processing.begin(started);
        // #411 A51: what the writer is doing, for a close that waits too long, and the work
        // budget of a read, both from this command's start on the writer's clock.
        let started_ms = (context.clock)();
        context.work.enter(command_operation(&command), started_ms);
        let work = read_work::ReadWork::started(&context.clock, started_ms, context.read_budget);
        // #422 LN-WS (R1): a read that serves a Runtime request (a view page, a subscription's
        // replay page) is bounded inside its SQLite statements too. The Runtime's own reads keep
        // their bound between rows: the policy driver ends on any cycle error, and their reads
        // are index-bounded.
        // #422 LN-7c C: so is the evidence target read of a client's confirmation.
        let work = if matches!(
            command,
            WriterCommand::ProjectViewPage { .. }
                | WriterCommand::ReplayPage { .. }
                | WriterCommand::EvidenceTarget { .. }
        ) {
            work.within_statements(context.read_check_vm_steps)
        } else if matches!(command, WriterCommand::TaggedState { .. })
            && std::mem::take(&mut start_load_due)
        {
            // The start's load goes on past the budget, says so when it is past it and how far once it
            // ends; every later read of the kind stops there, as any other read does.
            work.going_on_past_budget(context.read_overrun_report.clone())
        } else {
            work
        };
        #[cfg(any(test, feature = "test-hooks"))]
        if is_read_command(&command) {
            crate::read_hold::hold_reads_of(&hook_root);
        }
        // #422 LN-WS, tests: the statements this read reads with, while a recorder is armed.
        // Incident 12-27: a scheduled settlement's too, which reads its decision's chain.
        #[cfg(any(test, feature = "test-hooks"))]
        let recording = if is_read_command(&command)
            || matches!(
                command,
                WriterCommand::ReconcileScheduledPolicySettlement { .. }
            ) {
            crate::writer_statements::start(&hook_root)
        } else {
            None
        };
        let command_succeeded;
        match command {
            WriterCommand::ResolveArtifact {
                selection,
                deadline,
                response,
            } => {
                let result = store.resolve_artifact(&selection, deadline);
                command_succeeded = result.is_ok();
                if result.as_ref().is_err_and(GlobalLedgerError::terminal) {
                    let error = result.expect_err("terminal artifact resolution must be an error");
                    notify_terminal_failure(&mut subscribers, error.clone());
                    let _ = response.send(Err(error.clone()));
                    return Err(error);
                }
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::ReleaseLabPin {
                target,
                request,
                response,
            } => match store.release_lab_pin(target, request) {
                Ok((release, appended)) => {
                    context.publish(&store);
                    command_succeeded = true;
                    for event in &appended {
                        deliver_live_event(&mut subscribers, event);
                    }
                    command_observation.replied(response.send(Ok(release)).is_ok());
                }
                Err(error) => {
                    command_succeeded = false;
                    let terminal = error.terminal();
                    command_observation.replied(response.send(Err(error.clone())).is_ok());
                    if terminal {
                        notify_terminal_failure(&mut subscribers, error.clone());
                        return Err(error);
                    }
                }
            },
            WriterCommand::ReconcilePriorEpochCloses {
                writer,
                journal,
                after,
                deadline,
                response,
            } => {
                let result = store.reconcile_prior_epoch_closes(writer, &journal, after, deadline);
                match result {
                    Ok((next, appended)) => {
                        context.publish(&store);
                        command_succeeded = true;
                        for event in &appended {
                            deliver_live_event(&mut subscribers, event);
                        }
                        command_observation.replied(response.send(Ok(next)).is_ok());
                    }
                    Err(error) => {
                        command_observation.replied(response.send(Err(error.clone())).is_ok());
                        notify_terminal_failure(&mut subscribers, error.clone());
                        return Err(error);
                    }
                }
            }
            WriterCommand::RetentionCandidates { after, response } => {
                let result = store.retention_candidates(after);
                command_succeeded = result.is_ok();
                if let Err(error) = &result
                    && error.terminal()
                {
                    let error = error.clone();
                    command_observation.replied(response.send(result).is_ok());
                    notify_terminal_failure(&mut subscribers, error.clone());
                    return Err(error);
                }
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::RetainLiveFrames {
                live,
                cursor,
                max_objects,
                response,
            } => {
                let chunk = store.retain_live_objects_chunk(&live, cursor, max_objects);
                command_succeeded = true;
                command_observation.replied(response.send(Ok(chunk)).is_ok());
            }
            WriterCommand::AdmitArtifactEviction { guard, response } => {
                match store.admit_artifact_eviction(*guard) {
                    Ok((admission, appended)) => {
                        context.publish(&store);
                        command_succeeded = true;
                        for event in &appended {
                            deliver_live_event(&mut subscribers, event);
                        }
                        command_observation.replied(response.send(Ok(admission)).is_ok());
                    }
                    Err(error) => {
                        command_succeeded = false;
                        let terminal = error.terminal();
                        command_observation.replied(response.send(Err(error.clone())).is_ok());
                        if terminal {
                            notify_terminal_failure(&mut subscribers, error.clone());
                            return Err(error);
                        }
                    }
                }
            }
            WriterCommand::FinishArtifactEviction {
                permit,
                disposition,
                outcome,
                response,
            } => {
                let result = store.finish_artifact_eviction(*permit, disposition, outcome);
                let result = match result {
                    Ok(event) => {
                        context.publish(&store);
                        deliver_live_event(&mut subscribers, &event);
                        if disposition
                            == actingcommand_contract::ArtifactEvictionDisposition::Failed
                        {
                            Err(GlobalLedgerError::fatal(
                                LedgerCode::ArtifactEvictionFailed.code(),
                                LedgerLocation::FinishArtifactEviction.location(),
                            ))
                        } else {
                            Ok(event)
                        }
                    }
                    Err(error) => Err(error),
                };
                command_succeeded = result.is_ok();
                if let Err(error) = &result
                    && error.terminal()
                {
                    notify_terminal_failure(&mut subscribers, error.clone());
                    let _ = response.send(Err(error.clone()));
                    return Err(error.clone());
                }
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::Flush => {
                command_succeeded = true;
            }
            WriterCommand::CommittedSequence { event_id, response } => {
                let result = store.committed_sequence(&event_id);
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::ReconcileScheduledPolicySettlement {
                execution,
                intent_sequence,
                response,
            } => {
                let before = store.latest_sequence();
                let result =
                    store.reconcile_scheduled_policy_settlement(*execution, intent_sequence);
                command_succeeded = result.is_ok();
                let terminal = result.as_ref().is_err_and(GlobalLedgerError::terminal);
                // #422 QR-1: what the settlement committed (a refused one's execution too)
                // reaches the reader pool before its reply.
                if !terminal {
                    context.publish(&store);
                }
                if let Ok((completion, appended)) = &result {
                    command_observation.replied(response.send(Ok(completion.clone())).is_ok());
                    for event in appended {
                        deliver_live_event(&mut subscribers, event);
                    }
                }
                if terminal {
                    let error = result.expect_err("terminal settlement result must be an error");
                    notify_terminal_failure(&mut subscribers, error.clone());
                    let _ = response.send(Err(error.clone()));
                    return Err(error);
                }
                if let Err(error) = result {
                    // A settlement refusal is not terminal (#670 safety net); an execution
                    // appended before its completion was refused stays, and reaches the
                    // subscribers. LN-5: read back from the store; a failed read ends the writer.
                    let appended = store.query_within(
                        &EventQuery {
                            from_sequence: Some(before.saturating_add(1)),
                            ..EventQuery::default()
                        },
                        &read_work::ReadWork::unbounded(),
                        LedgerLocation::ReconcileScheduledPolicySettlement.location(),
                    );
                    match appended {
                        Ok(appended) => {
                            for event in &appended {
                                deliver_live_event(&mut subscribers, event);
                            }
                            command_observation.replied(response.send(Err(error)).is_ok());
                        }
                        Err(read_error) => {
                            notify_terminal_failure(&mut subscribers, read_error.clone());
                            let _ = response.send(Err(read_error.clone()));
                            return Err(read_error);
                        }
                    }
                }
            }
            WriterCommand::Query { query, response } => {
                whole_ledger_query = LedgerWriterPeak::scans_whole_ledger(&query);
                let result =
                    store.query_within(&query, &work, LedgerLocation::QueryEvents.location());
                statistics.record_read(result.as_ref().map_or(0, Vec::len));
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::QueryPage {
                query,
                after_sequence,
                through_sequence,
                page_events,
                response,
            } => {
                let result = if (1..=MAX_QUERY_PAGE_EVENTS).contains(&page_events)
                    && after_sequence <= through_sequence
                {
                    store.query_page(
                        &query,
                        (after_sequence, through_sequence),
                        page_events,
                        &work,
                        LedgerLocation::QueryEventPage.location(),
                    )
                } else {
                    Err(GlobalLedgerError::request(
                        LedgerCode::InvalidQueryPage.code(),
                        LedgerLocation::QueryEventPage.location(),
                    ))
                };
                statistics.record_read(result.as_ref().map_or(0, Vec::len));
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            // Rows of the index table only; no record is read.
            WriterCommand::IndexList {
                role,
                prefixes,
                response,
            } => {
                let result = store.index_list(role, &prefixes);
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::IndexRecords {
                role,
                rows,
                response,
            } => {
                let result = store.index_records(role, rows, &work);
                statistics.record_read(result.as_ref().map_or(0, Vec::len));
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::TaggedState { prefixes, response } => {
                let result = store.tagged_state(&prefixes, &work);
                statistics.record_read(result.as_ref().map_or(0, |state| state.records.len()));
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::EvidenceTarget { target, response } => {
                let result = store
                    .evidence_target_known(&target, &work)
                    .and_then(|known| {
                        known.ok_or_else(|| {
                            read_work::ReadWork::exceeded(LedgerLocation::QueryEvents.location())
                        })
                    });
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::ArtifactRecords {
                artifacts,
                through_sequence,
                response,
            } => {
                let result = store.artifact_records(
                    &artifacts,
                    through_sequence,
                    &work,
                    LedgerLocation::QueryEvents.location(),
                );
                statistics.record_read(result.as_ref().map_or(0, Vec::len));
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            // Workflow #485 START-1: link rows only; no record is read.
            WriterCommand::RunStarts {
                after,
                through,
                response,
            } => {
                let result = store.run_starts(after, through);
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::ProjectViewPage {
                query,
                profile,
                request,
                response,
            } => {
                let mut observation = Some(LedgerProjectViewObservation::default());
                let result =
                    store.project_view_page(&query, profile, &request, &mut observation, &work);
                command_observation.project_view = observation;
                command_succeeded = result.is_ok();
                if result.as_ref().is_err_and(GlobalLedgerError::terminal) {
                    let error = result.expect_err("terminal view query must be an error");
                    notify_terminal_failure(&mut subscribers, error.clone());
                    let _ = response.send((Err(error.clone()), observation));
                    return Err(error);
                }
                command_observation.replied(response.send((result, observation)).is_ok());
            }
            WriterCommand::ProjectSchedulingOutcomes {
                expected,
                through_sequence,
                response,
            } => {
                let terminal_sequence = expected.terminal_sequence();
                let actual_high_watermark = store.latest_sequence();
                let result = if through_sequence > actual_high_watermark {
                    Err(GlobalLedgerError::request(
                        LedgerCode::OutcomeProjectionPositionInvalid.code(),
                        LedgerLocation::ProjectSchedulingOutcomes.location(),
                    ))
                } else if terminal_sequence > through_sequence {
                    Err(GlobalLedgerError::request(
                        SharedCode::OutcomeProjectionNotReady.code(),
                        LedgerLocation::ProjectSchedulingOutcomes.location(),
                    ))
                } else {
                    // #411 A51 (R2): each read stops where the command's budget runs out.
                    let operation = LedgerLocation::ProjectSchedulingOutcomes.location();
                    (|| {
                        let mut terminals = Vec::new();
                        for event_type in [
                            EventType::TaskCompleted,
                            EventType::TaskFailed,
                            EventType::TaskCancelled,
                        ] {
                            let remaining = 2_usize.saturating_sub(terminals.len());
                            if remaining == 0 {
                                break;
                            }
                            terminals.extend(store.query_page(
                                &EventQuery {
                                    to_sequence: Some(through_sequence),
                                    event_type: Some(event_type),
                                    instance_id: Some(expected.instance_id()),
                                    correlation_id: Some(expected.correlation_id()),
                                    task_id: Some(expected.task_id()),
                                    run_id: Some(expected.run_id()),
                                    lease_id: Some(expected.lease_id()),
                                    ..EventQuery::default()
                                },
                                (0, through_sequence),
                                remaining,
                                &work,
                                operation,
                            )?);
                        }
                        terminals.sort_by_key(PersistedEvent::sequence);
                        let admissions = store.query_page(
                            &EventQuery {
                                to_sequence: Some(terminal_sequence.saturating_sub(1)),
                                event_type: Some(EventType::PolicyDispatchAdmitted),
                                instance_id: Some(expected.instance_id()),
                                correlation_id: Some(expected.correlation_id()),
                                task_id: Some(expected.task_id()),
                                run_id: Some(expected.run_id()),
                                ..EventQuery::default()
                            },
                            (0, terminal_sequence.saturating_sub(1)),
                            2,
                            &work,
                            operation,
                        )?;
                        let leases = store.query_page(
                            &EventQuery {
                                to_sequence: Some(terminal_sequence.saturating_sub(1)),
                                event_type: Some(EventType::LeaseGranted),
                                instance_id: Some(expected.instance_id()),
                                correlation_id: Some(expected.correlation_id()),
                                task_id: Some(expected.task_id()),
                                run_id: Some(expected.run_id()),
                                lease_id: Some(expected.lease_id()),
                                ..EventQuery::default()
                            },
                            (0, terminal_sequence.saturating_sub(1)),
                            2,
                            &work,
                            operation,
                        )?;
                        projection::project_scheduling_outcomes(
                            &terminals,
                            &admissions,
                            &leases,
                            through_sequence,
                            &expected,
                        )
                    })()
                };
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::LatestSequence { response } => {
                command_observation.replied(response.send(Ok(store.latest_sequence())).is_ok());
                command_succeeded = true;
            }
            WriterCommand::Subscribe { cursor, response } => {
                let replay_through_sequence = store.latest_sequence();
                let (live, live_receiver) = mpsc::sync_channel(subscription_capacity);
                let (terminal, terminal_receiver) = mpsc::sync_channel(1);
                let liveness = Arc::new(());
                let registration = SubscriptionRegistration {
                    replay_through_sequence,
                    live: live_receiver,
                    terminal: terminal_receiver,
                    liveness: Arc::clone(&liveness),
                };
                let replied = response.send(Ok(registration)).is_ok();
                command_observation.replied(replied);
                if replied {
                    subscribers.push(ActiveSubscription {
                        after_sequence: cursor.after_sequence.max(replay_through_sequence),
                        live,
                        terminal,
                        liveness: Arc::downgrade(&liveness),
                    });
                }
                command_succeeded = true;
            }
            WriterCommand::ReplayPage {
                after_sequence,
                through_sequence,
                page_events,
                response,
            } => {
                let result = if (1..=MAX_REPLAY_PAGE_EVENTS).contains(&page_events) {
                    store.replay_page(
                        (after_sequence, through_sequence),
                        page_events,
                        &work,
                        LedgerLocation::ReplaySubscription.location(),
                    )
                } else {
                    Err(GlobalLedgerError::fatal(
                        LedgerCode::InvalidReplayPageSize.code(),
                        LedgerLocation::ReplaySubscription.location(),
                    ))
                };
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::Project {
                query,
                profile,
                response,
            } => {
                let result = store
                    .query_within(&query, &work, LedgerLocation::ProjectEvents.location())
                    .map(|events| {
                        events
                            .iter()
                            .map(|event| projection::project(event, profile))
                            .collect()
                    });
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::ProjectPage {
                query,
                profile,
                after_sequence,
                through_sequence,
                page_events,
                response,
            } => {
                let result = if (1..=MAX_QUERY_PAGE_EVENTS).contains(&page_events)
                    && after_sequence <= through_sequence
                {
                    store
                        .query_page(
                            &query,
                            (after_sequence, through_sequence),
                            page_events,
                            &work,
                            LedgerLocation::ProjectEventPage.location(),
                        )
                        .map(|events| {
                            events
                                .iter()
                                .map(|event| {
                                    projection::project_at(event, profile, through_sequence)
                                })
                                .collect()
                        })
                } else {
                    Err(GlobalLedgerError::request(
                        LedgerCode::InvalidQueryPage.code(),
                        LedgerLocation::ProjectEventPage.location(),
                    ))
                };
                command_succeeded = result.is_ok();
                command_observation.replied(response.send(result).is_ok());
            }
            WriterCommand::Shutdown { response } => {
                // Workflow #383 AO-2 (§8.2): the capture queue is drained before the ledger
                // closes; a drain that cannot be written stops the writer by §9.2.
                if let Err(error) = drain_captured(
                    &mut store,
                    queue,
                    &mut subscribers,
                    previous_writer_work,
                    context,
                ) {
                    let _ = response.send(Err(error.clone()));
                    return Err(error);
                }
                let result = store.close();
                match result {
                    Ok(()) => {
                        notify_terminal_failure(
                            &mut subscribers,
                            GlobalLedgerError::request(
                                LedgerCode::SubscriptionClosed.code(),
                                LedgerLocation::ShutdownWriter.location(),
                            ),
                        );
                        let _ = response.send(Ok(()));
                        return Ok(());
                    }
                    Err(error) => {
                        notify_terminal_failure(&mut subscribers, error.clone());
                        let _ = response.send(Err(error.clone()));
                        return Err(error);
                    }
                }
            }
            #[cfg(test)]
            WriterCommand::TestTerminalFailure { error } => {
                notify_terminal_failure(&mut subscribers, error.clone());
                return Err(error);
            }
            #[cfg(test)]
            WriterCommand::TestSubscriberCount { response } => {
                command_observation.replied(response.send(subscribers.len()).is_ok());
                command_succeeded = true;
            }
            #[cfg(test)]
            WriterCommand::TestSeedFrameObjects { count, response } => {
                let seeded = store.seed_frame_objects_for_test(count);
                command_observation.replied(response.send(seeded).is_ok());
                command_succeeded = true;
            }
        }
        let finished = Instant::now();
        command_observation
            .processing
            .finish(finished, command_succeeded);
        if command_observation.after_reply.started_at.is_some() {
            command_observation.after_reply.finish(finished, true);
        }
        statistics.record_writer_command(
            kind,
            finished.saturating_duration_since(started),
            whole_ledger_query,
        );
        #[cfg(any(test, feature = "test-hooks"))]
        crate::writer_statements::finish(
            recording,
            kind,
            finished.saturating_duration_since(started),
            work.bound_callbacks(),
        );
        previous_writer_work = command_observation;
        context.work.leave();
    }
    drain_captured(
        &mut store,
        queue,
        &mut subscribers,
        previous_writer_work,
        context,
    )?;
    let result = store.close();
    match &result {
        Ok(()) => notify_terminal_failure(
            &mut subscribers,
            GlobalLedgerError::request(
                LedgerCode::SubscriptionClosed.code(),
                LedgerLocation::CloseWriter.location(),
            ),
        ),
        Err(error) => notify_terminal_failure(&mut subscribers, error.clone()),
    }
    result
}

fn deliver_live_event(subscribers: &mut Vec<ActiveSubscription>, event: &PersistedEvent) {
    subscribers.retain(|subscriber| {
        if subscriber.liveness.upgrade().is_none() {
            return false;
        }
        if event.sequence() <= subscriber.after_sequence {
            return true;
        }
        match subscriber.live.try_send(event.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                let _ = subscriber
                    .terminal
                    .try_send(GlobalLedgerError::subscription_lagged(event.sequence()));
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    });
}

fn notify_terminal_failure(subscribers: &mut Vec<ActiveSubscription>, error: GlobalLedgerError) {
    subscribers.retain(|subscriber| subscriber.terminal.try_send(error.clone()).is_ok());
}

fn send_command(
    sender: &SyncSender<WriterCommand>,
    command: WriterCommand,
    operation: Location,
) -> GlobalLedgerResult<()> {
    match sender.try_send(command) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(GlobalLedgerError::fatal(
            LedgerCode::IngressFull.code(),
            operation,
        )),
        Err(TrySendError::Disconnected(_)) => Err(GlobalLedgerError::fatal(
            LedgerCode::WriterUnavailable.code(),
            operation,
        )),
    }
}

/// Waits at most `timeout` for one writer reply. Workflow #383 AO-1 (§9.1, §9.5): a wait that
/// runs out is the error `writer_response_timeout`, not a fatal failure; a stalled write attempt
/// is the probe's to stop. Incident 12-27: the Runtime's writes are not waited for here
/// (`GlobalLedger::receive_written`).
fn receive_response<T>(
    receiver: Receiver<T>,
    operation: Location,
    timeout: Duration,
) -> GlobalLedgerResult<T> {
    match receiver.recv_timeout(timeout) {
        Ok(result) => Ok(result),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(GlobalLedgerError::request(
            LedgerCode::WriterResponseTimeout.code(),
            operation,
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(GlobalLedgerError::fatal(
            LedgerCode::WriterUnavailable.code(),
            operation,
        )),
    }
}

fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod recovery_tests;

#[cfg(test)]
mod read_only_tests;

#[cfg(test)]
#[path = "global/v2_tests.rs"]
mod v2_tests;
