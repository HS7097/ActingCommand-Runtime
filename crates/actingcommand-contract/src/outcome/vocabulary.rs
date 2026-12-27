// SPDX-License-Identifier: AGPL-3.0-only

//! The vocabularies the outcome module itself needs, the vocabularies several owner crates
//! share, and the vocabulary tokens of existing contract enums. The outcome guard (G7) checks
//! each against the catalog's `vocabularies`.

use super::VocabularyToken;
use crate::{
    EventActor, EventSource, InstallSlot, InstallTransitionPhase, LedgerCheckInterruption,
    LedgerCheckPhase, LedgerSegmentEdge, LedgerSource, RuntimeReceiptState, Sensitivity,
};

crate::outcome_vocabulary! {
    /// How a link relates to the outcome it is attached to (vocabulary `cause_relation`).
    pub enum CauseRelation: "cause_relation" {
        CausedBy => "caused_by",
        Cleanup => "cleanup",
        Secondary => "secondary",
        Recording => "recording",
        Related => "related",
        AfterCommit => "after_commit",
        Note => "note",
        DiagnosticSummary => "diagnostic_summary",
        CapacityStartupCleanup => "capacity_startup_cleanup",
        CaptureFailureRecord => "capture_failure_record",
        CaptureFrameContext => "capture_frame_context",
        CloseUnlockLedger => "close_unlock_ledger",
        CommittedPlanningFact => "committed_planning_fact",
        DiagnosticCleanup => "diagnostic_cleanup",
        ExportFailure => "export_failure",
        FatalMark => "fatal_mark",
        GeometryObservation => "geometry_observation",
        GeometryRecheck => "geometry_recheck",
        InstallFailureRecording => "install_failure_recording",
        PackageAdmission => "package_admission",
        PlanningAttempt => "planning_attempt",
        PriorCapacityAdmission => "prior_capacity_admission",
        PriorEpochStartupCleanup => "prior_epoch_startup_cleanup",
        PriorTask => "prior_task",
        RetentionStartupCleanup => "retention_startup_cleanup",
        SelectionRecord => "selection_record",
        SelectionRecordLedger => "selection_record_ledger",
        SideFileCleanup => "side_file_cleanup",
        StartupCleanup => "startup_cleanup",
        AdmissionRecord => "admission_record",
        DiagnosticArchive => "diagnostic_archive",
        LifecycleRecord => "lifecycle_record",
    }
}

crate::outcome_vocabulary! {
    /// How the recovery ladder's trigger matching reads a code (vocabulary `ladder_class`,
    /// Workflow #387 model v1.2 §3.2). Every catalog code names exactly one: the first row of the
    /// decision table, in this order, that the code meets.
    pub enum LadderClass: "ladder_class" {
        PlannedStop => "planned_stop",
        BudgetOrPermission => "budget_or_permission",
        DeclarationError => "declaration_error",
        PackLogicMismatch => "pack_logic_mismatch",
        EnvironmentFault => "environment_fault",
        StabilityWarning => "stability_warning",
        NotApplicable => "none",
    }
}

crate::outcome_vocabulary! {
    /// The third party whose text `raw_text` carries (vocabulary `raw_source`).
    pub enum RawSource: "raw_source" {
        Os => "os",
        Sqlite => "sqlite",
        Adb => "adb",
        MumuManager => "mumu_manager",
        Nemu => "nemu",
        Vision => "vision",
        Json => "json",
        Zip => "zip",
        Toml => "toml",
        Http => "http",
        Process => "process",
        Panic => "panic",
        Other => "other",
    }
}

crate::outcome_vocabulary! {
    /// The Rust `io::ErrorKind` of an I/O failure in snake_case (vocabulary `io_kind`).
    pub enum IoKind: "io_kind" {
        NotFound => "not_found",
        PermissionDenied => "permission_denied",
        ConnectionRefused => "connection_refused",
        ConnectionReset => "connection_reset",
        HostUnreachable => "host_unreachable",
        NetworkUnreachable => "network_unreachable",
        ConnectionAborted => "connection_aborted",
        NotConnected => "not_connected",
        AddrInUse => "addr_in_use",
        AddrNotAvailable => "addr_not_available",
        NetworkDown => "network_down",
        BrokenPipe => "broken_pipe",
        AlreadyExists => "already_exists",
        WouldBlock => "would_block",
        NotADirectory => "not_a_directory",
        IsADirectory => "is_a_directory",
        DirectoryNotEmpty => "directory_not_empty",
        ReadOnlyFilesystem => "read_only_filesystem",
        StorageFull => "storage_full",
        FileTooLarge => "file_too_large",
        ResourceBusy => "resource_busy",
        InvalidFilename => "invalid_filename",
        CrossesDevices => "crosses_devices",
        InvalidInput => "invalid_input",
        InvalidData => "invalid_data",
        TimedOut => "timed_out",
        WriteZero => "write_zero",
        Interrupted => "interrupted",
        Unsupported => "unsupported",
        UnexpectedEof => "unexpected_eof",
        OutOfMemory => "out_of_memory",
        Other => "other",
        /// A kind this vocabulary does not list; `os_error` and `raw_text` tell more.
        Uncategorized => "uncategorized",
    }
}

crate::outcome_vocabulary! {
    /// The I/O verb that failed (vocabulary `io_op`).
    pub enum IoOp: "io_op" {
        Open => "open",
        Read => "read",
        Write => "write",
        Create => "create",
        CreateDir => "create_dir",
        Rename => "rename",
        Remove => "remove",
        Inspect => "inspect",
        Metadata => "metadata",
        Exists => "exists",
        ReadDir => "read_dir",
        Canonicalize => "canonicalize",
        Absolute => "absolute",
        Locate => "locate",
        Seek => "seek",
        Sync => "sync",
        CloneHandle => "clone_handle",
        Hash => "hash",
        Lock => "lock",
        Spawn => "spawn",
        Wait => "wait",
    }
}

crate::outcome_vocabulary! {
    /// The state of one file in an integrity check (vocabulary `file_state`; Workflow #378 A6a
    /// reports the install root's adb files with it).
    pub enum FileState: "file_state" {
        Ok => "ok",
        Missing => "missing",
        Sha256Mismatch => "sha256_mismatch",
        Unreadable => "unreadable",
        /// External runners R1: an external runner's own folder (`home`), which is no file, leads to
        /// the same place on the disk as another runner's.
        HomeShared => "home_shared",
        /// External runners R1: that folder is not there, or cannot be resolved.
        HomeUnresolved => "home_unresolved",
    }
}

// ---- Workflow #411 B15 R0 (declared remedies, contracts/remedies.md): begin ----
crate::outcome_vocabulary! {
    /// The source that decided a remedy's allowed capabilities or a parameter's value
    /// (vocabulary `remedy_source`), in the order the Runtime consults them. The policy crate
    /// records it on its remedy reasons and run parameters.
    pub enum RemedySource: "remedy_source" {
        /// The instance's target record `session.remedy.choices`.
        Target => "target",
        /// The configuration rows in effect for the instance.
        Configuration => "configuration",
        /// The package's declared default.
        Package => "package",
    }
}

crate::outcome_vocabulary! {
    /// Why a remedy cannot be used, or why a blocked task stopped for a person (vocabulary
    /// `remedy_problem`). The policy crate's stop reasons, the host's check-config notes and
    /// resource tooling's bundle report share it.
    pub enum RemedyProblem: "remedy_problem" {
        /// No target record, configuration row or package default names the need.
        NoChoice => "no_choice",
        /// The deciding source says no remedy for the need.
        ChoiceNone => "choice_none",
        /// A choice names a capability the remedy does not list or leaves nothing allowed, or a
        /// configuration row names a need or capability no bound package declares.
        ChoiceInvalid => "choice_invalid",
        /// A chosen parameter or value is not one the provider declares.
        ParameterInvalid => "parameter_invalid",
        /// No catalog task on the instance is bound to a package that provides the capability.
        CapabilityUnbound => "capability_unbound",
        /// The remedy's providers lie on a cycle or are already in the chain.
        Cycle => "cycle",
        /// Providers of one capability declare different parameters.
        ParametersMismatch => "parameters_mismatch",
        /// Every provider is paused, suspended or disabled for the instance.
        ProviderUnavailable => "provider_unavailable",
        /// A layer used its requests of the round and the block remained.
        RoundLimit => "round_limit",
        /// A provider at the third layer of the chain ended blocked again.
        DepthLimit => "depth_limit",
        /// No package of the game root provides the capability.
        CapabilityUnprovided => "capability_unprovided",
    }
}
// ---- Workflow #411 B15 R0: end ----

crate::outcome_vocabulary! {
    /// Where a blackout comes from (vocabulary `blackout_source`; Workflow #386 SR-4a1, SCH-M
    /// §3.2 D-1). The configuration crate names the list a refused entry is in; the policy
    /// crate's blackout judgement and the host's deferrals name the source of the entry they
    /// report.
    pub enum BlackoutSource: "blackout_source" {
        /// The machine-wide list `scheduling.blackout.host`.
        Host => "host",
        /// The instance's own list `instance.<instance id>.scheduling.blackout`.
        Instance => "instance",
        /// A `maintenance` event of the active catalog's timeline.
        Catalog => "catalog",
    }
}

crate::outcome_vocabulary! {
    /// Who started a run that a client cannot stop (vocabulary `run_origin`; Workflow #429 R-6):
    /// `StopInstanceRun` refuses it with `scheduled_contained_task_not_client_cancellable`, naming
    /// it, and a pause or a person's hold stops it instead. Since 0.12.55 (R-6b2) only `host` is
    /// produced: a policy run is stopped and settles as a stop.
    pub enum RunOrigin: "run_origin" {
        /// A run the scheduler dispatched (a policy run). The first slice of R-6 (0.12.53) refused
        /// it with this token; since 0.12.55 (R-6b2) `StopInstanceRun` stops it, and the token
        /// stays registered.
        Policy => "policy",
        /// A run the Runtime starts for itself: a startup package, a recovery ladder rung or an
        /// idle action's rest.
        Host => "host",
    }
}

crate::outcome_vocabulary! {
    /// Which kind of invalid state ended a contained task's run with the shared code
    /// `contained_task_state_invalid` (vocabulary `state_problem`; Workflow #428 DIAG-SI, register
    /// §1.320, since 0.12.55). The kernel and the host emit the code at many places; each place
    /// gives its kind, and the page (`page_id`), the operation (`pack_operation_id`) and the stage
    /// (`phase_id`) where it knows them.
    pub enum StateProblem: "state_problem" {
        /// No operation of the stage the run is in (of the package, for a route without stages)
        /// leaves the page the run observes, and the page is no target and no error page of the
        /// package: an authoring error of the package.
        NoMoveFromPage => "no_move_from_page",
        /// The run's state machine refused a transition the kernel asked of it in its state.
        TransitionRefused => "transition_refused",
        /// A Runtime-internal invariant broke: a value that cannot be absent was absent, an
        /// arithmetic that cannot fail failed, or an answer that is never given was given.
        RuntimeInvariant => "runtime_invariant",
        /// A state the run's layers or a package registry hold is not one the host can use (the
        /// run's navigation or interrupt state, an admitted layer package, a registry entry).
        HeldStateUnusable => "held_state_unusable",
        /// Workflow #503 LIST-A (since 0.12.90): a frame of a field list's group was collected
        /// after the list was decided on its end frame: the package's route brought the run back
        /// to a page of the group (a stage of a phased route that goes on past the list's end
        /// page, for example), an authoring error of the package.
        FrameAfterListEnd => "frame_after_list_end",
    }
}

crate::outcome_vocabulary! {
    /// Which part of a round of the ledger's background check has been missing for too long, on
    /// `ledger_check_overdue` (vocabulary `ledger_check_part`; `contracts/ledger-observer.md` §15,
    /// since 0.12.196).
    pub enum LedgerCheckPart: "ledger_check_part" {
        /// No pass has read every record within the limit, so the check of the whole database file
        /// after it had no chance either.
        Rows => "rows",
        /// A pass has; the check of the whole database file after it has not run to its end.
        WholeFile => "whole_file",
    }
}

impl IoKind {
    /// The token of a Rust error kind; a kind this vocabulary does not list is `uncategorized`.
    pub fn from_error_kind(kind: std::io::ErrorKind) -> Self {
        use std::io::ErrorKind as Kind;
        match kind {
            Kind::NotFound => Self::NotFound,
            Kind::PermissionDenied => Self::PermissionDenied,
            Kind::ConnectionRefused => Self::ConnectionRefused,
            Kind::ConnectionReset => Self::ConnectionReset,
            Kind::HostUnreachable => Self::HostUnreachable,
            Kind::NetworkUnreachable => Self::NetworkUnreachable,
            Kind::ConnectionAborted => Self::ConnectionAborted,
            Kind::NotConnected => Self::NotConnected,
            Kind::AddrInUse => Self::AddrInUse,
            Kind::AddrNotAvailable => Self::AddrNotAvailable,
            Kind::NetworkDown => Self::NetworkDown,
            Kind::BrokenPipe => Self::BrokenPipe,
            Kind::AlreadyExists => Self::AlreadyExists,
            Kind::WouldBlock => Self::WouldBlock,
            Kind::NotADirectory => Self::NotADirectory,
            Kind::IsADirectory => Self::IsADirectory,
            Kind::DirectoryNotEmpty => Self::DirectoryNotEmpty,
            Kind::ReadOnlyFilesystem => Self::ReadOnlyFilesystem,
            Kind::StorageFull => Self::StorageFull,
            Kind::FileTooLarge => Self::FileTooLarge,
            Kind::ResourceBusy => Self::ResourceBusy,
            Kind::InvalidFilename => Self::InvalidFilename,
            Kind::CrossesDevices => Self::CrossesDevices,
            Kind::InvalidInput => Self::InvalidInput,
            Kind::InvalidData => Self::InvalidData,
            Kind::TimedOut => Self::TimedOut,
            Kind::WriteZero => Self::WriteZero,
            Kind::Interrupted => Self::Interrupted,
            Kind::Unsupported => Self::Unsupported,
            Kind::UnexpectedEof => Self::UnexpectedEof,
            Kind::OutOfMemory => Self::OutOfMemory,
            Kind::Other => Self::Other,
            _ => Self::Uncategorized,
        }
    }
}

impl VocabularyToken for Sensitivity {
    const VOCABULARY: &'static str = "sensitivity";

    fn token(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Internal => "internal",
            Self::Sensitive => "sensitive",
            Self::Secret => "secret",
        }
    }
}

impl VocabularyToken for InstallSlot {
    const VOCABULARY: &'static str = "slot";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

impl VocabularyToken for InstallTransitionPhase {
    const VOCABULARY: &'static str = "install_phase";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

impl VocabularyToken for RuntimeReceiptState {
    const VOCABULARY: &'static str = "receipt_state";

    fn token(self) -> &'static str {
        match self {
            Self::Admitted => "admitted",
            Self::Observed => "observed",
            Self::Queued => "queued",
            Self::Denied => "denied",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// The source a request's envelope names, as `runtime_shutdown_accepted` says who asked; the
/// tokens are the envelope's own spellings.
impl VocabularyToken for EventSource {
    const VOCABULARY: &'static str = "event_source";

    fn token(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Scheduler => "scheduler",
            Self::Device => "device",
            Self::Cli => "cli",
            Self::Ui => "ui",
            Self::Lab => "lab",
            Self::System => "system",
            Self::Adapter => "adapter",
        }
    }
}

/// The actor a request's envelope names, as `runtime_shutdown_accepted` says who asked; the
/// tokens are the envelope's own spellings.
impl VocabularyToken for EventActor {
    const VOCABULARY: &'static str = "event_actor";

    fn token(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Runtime => "runtime",
            Self::Scheduler => "scheduler",
            Self::Cli => "cli",
            Self::Ui => "ui",
            Self::Lab => "lab",
            Self::Agent => "agent",
            Self::System => "system",
        }
    }
}

/// Workflow #383 AO-2: the source a ledger observer code names (`ledger_store_revision_skipped`).
impl VocabularyToken for LedgerSource {
    const VOCABULARY: &'static str = "ledger_source";

    fn token(self) -> &'static str {
        match self {
            Self::InstanceFacts => "instance_facts",
            Self::RuntimeFacts => "runtime_facts",
            Self::DecisionMemory => "decision_memory",
            Self::FactRefreshTransitions => "fact_refresh_transitions",
        }
    }
}

/// Workflow #383 AO-2: the edge of a reported watermark or spill segment.
impl VocabularyToken for LedgerSegmentEdge {
    const VOCABULARY: &'static str = "segment_edge";

    fn token(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Ended => "ended",
        }
    }
}

/// Since 0.12.196 (`contracts/ledger-observer.md` §15): where the ledger's background check stands,
/// in its own records, and `searching` in its first daemon line of an open alone. The tokens are the
/// wire's own spellings.
impl VocabularyToken for LedgerCheckPhase {
    const VOCABULARY: &'static str = "ledger_check_phase";

    fn token(self) -> &'static str {
        match self {
            Self::Searching => "searching",
            Self::Rows => "rows",
            Self::WholeFile => "whole_file",
            Self::Waiting => "waiting",
        }
    }
}

/// Since 0.12.196: what ended the ledger's latest unfinished whole-file check, in its own records.
/// The tokens are the wire's own spellings.
impl VocabularyToken for LedgerCheckInterruption {
    const VOCABULARY: &'static str = "ledger_check_interruption";

    fn token(self) -> &'static str {
        match self {
            Self::LogOverLimit => "log_over_limit",
            Self::RuntimeEnded => "runtime_ended",
        }
    }
}
