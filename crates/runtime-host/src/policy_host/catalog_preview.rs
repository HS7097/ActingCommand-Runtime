// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #361 C3: the startup catalog plan, previewed for `actingd check-config` without
//! touching the state root. The ledger is read selectively (Workflow #375 R375-3; SQLite
//! read-only, no owner lock, no referenced material): the authenticated head, the contiguity of
//! the stored sequences and only the records the plan uses, each authenticated on its own, so
//! the preview does not establish the integrity of other records (the background re-check and
//! `ledger-maintenance verify --full` check every record). The State documents are read through a
//! read-only view of the same database and the catalog generations from their immutable
//! directories, so the preview runs beside a running daemon: it takes no lock, never writes the
//! database and stages nothing (SQLite may leave the `-wal` / `-shm` sidecars of a cleanly
//! stopped root). The ledger and the State documents are both read without the whole-file
//! `PRAGMA quick_check(1)` (R375-3 v1.2): page-level damage in parts of the file the preview
//! does not read is left to the background re-check and `ledger-maintenance verify --full`. The
//! decision and the
//! approval plan are the functions startup uses.

use super::catalog_transaction::{CATALOG_PROJECTION_TYPES, catalog_projection_events};
use super::*;
use crate::approval::ApprovalProjection;
use crate::catalog_plan::{
    CatalogApprovalPlan, CatalogLineage, CatalogTransitionPlanKind, CatalogTransitionRequest,
    decide_catalog_transition, plan_catalog_approvals,
};
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::SharedCode;
use std::time::Duration;

const OPERATION: HostLocation = HostLocation::PreviewPolicyCatalog;
/// How long the preview may spend reading the ledger. Review P4: well under the 90 s that
/// `acsetup` gives `check-config`, so a slow read ends as the reader's own typed refusal
/// (`ledger_read_budget_exceeded`) and not as the caller's kill.
const PREVIEW_LEDGER_DEADLINE: Duration = Duration::from_secs(60);
/// How many times at most [`read_state`] reads the ledger and the active pointer of a state root
/// whose two disagree (fix round 1 of the coordinator's ruling of 12-08 on the Lab's gaps,
/// second slice): the first read and two more, every one within [`PREVIEW_LEDGER_DEADLINE`].
const PREVIEW_STATE_READS: u32 = 3;
/// The materials whose absence makes a state root fresh, as at startup.
const STATE_MATERIALS: [&str; 5] = [
    "runtime-state.sqlite",
    "runtime-state.key",
    "ledger",
    "release-blobs",
    "artifacts",
];

/// What the preview reads: the configured state root and policy.
pub struct CatalogPreviewRequest<'a> {
    pub state_root: &'a Path,
    /// The configured catalog; `None` when the configuration has no `policy` (driver off).
    pub catalog: Option<&'a CatalogSources>,
    pub transition: Option<&'a CatalogTransitionRequest>,
    pub approval_ids: &'a [String],
}

/// The startup plan as the preview found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPreview {
    state_root_present: bool,
    active: Option<CatalogGeneration>,
    configured: Option<CatalogGeneration>,
    plan: Option<CatalogTransitionPlanKind>,
    approvals: Option<CatalogApprovalPlan>,
    phases: CatalogPreviewPhases,
}

/// Review P4: how long each phase of the preview took, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CatalogPreviewPhases {
    /// Compiling the configured catalog in memory.
    pub compile_ms: u64,
    /// Reading and authenticating the ledger head, the contiguity of its sequences and the
    /// records the plan uses (the catalog and approval records); summed over the preview's reads
    /// when it reads again (fix round 1 of the coordinator's ruling of 12-08 on the Lab's gaps).
    pub ledger_ms: u64,
    /// Opening the State documents, projecting the catalog lineage and loading the active
    /// generation; summed over the preview's reads as `ledger_ms` is.
    pub projection_ms: u64,
    /// Projecting the approval decisions and deciding the plan and its approvals.
    pub approvals_ms: u64,
    /// The whole preview.
    pub total_ms: u64,
}

impl CatalogPreview {
    /// Whether the state root exists. An existing root without any state material reads as
    /// a fresh one: nothing is active and nothing was decided.
    pub fn state_root_present(&self) -> bool {
        self.state_root_present
    }

    /// The generation the ledger projects as active.
    pub fn active(&self) -> Option<&CatalogGeneration> {
        self.active.as_ref()
    }

    /// The configured generation, compiled in memory; `None` without a `policy` section.
    pub fn configured(&self) -> Option<&CatalogGeneration> {
        self.configured.as_ref()
    }

    /// The plan startup would make; `None` without a `policy` section.
    pub fn plan(&self) -> Option<CatalogTransitionPlanKind> {
        self.plan
    }

    /// The approvals startup would record; `None` without a `policy` section.
    pub fn approvals(&self) -> Option<&CatalogApprovalPlan> {
        self.approvals.as_ref()
    }

    /// How long each phase took.
    pub fn phases(&self) -> CatalogPreviewPhases {
        self.phases
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The records the plan uses: the catalog replay's types and the approval decisions.
fn preview_event_types() -> Vec<EventType> {
    let mut types = CATALOG_PROJECTION_TYPES.to_vec();
    types.push(EventType::ApprovalDecision);
    types
}

/// The ledger-derived inputs of the plan.
struct StateSnapshot {
    active: Option<CatalogGeneration>,
    lineage: CatalogLineage,
    approvals: ApprovalProjection,
}

/// `actingd check-config`'s preview of startup's catalog plan (Workflow #361 C3). A refusal
/// is the error startup would fail with: the plan's code (`catalog_activation_not_newer`,
/// `catalog_transition_expectation_mismatch`, `catalog_replace_version_not_newer`,
/// `policy_catalog_approval_conflict`, ...) or the ledger's own.
pub fn preview_policy_catalog_transition(
    preview: &CatalogPreviewRequest<'_>,
) -> RuntimeHostResult<CatalogPreview> {
    let started = Instant::now();
    let mut phases = CatalogPreviewPhases::default();
    let configured = preview
        .catalog
        .map(|sources| {
            compile_catalog(sources)
                .map(|compiled| generation_from(&compiled, sources))
                .map_err(|_| request(HostCode::CatalogCompileFailed, OPERATION))
        })
        .transpose()?;
    phases.compile_ms = elapsed_ms(started);
    let state_root_present = preview
        .state_root
        .try_exists()
        .map_err(|_| fatal(SharedCode::StateRootInspectFailed, OPERATION))?;
    let snapshot = if state_root_present {
        read_state(preview.state_root, &mut phases)?
    } else {
        None
    };
    let empty = CatalogLineage::default();
    let (active, lineage, approvals) = match &snapshot {
        Some(snapshot) => (
            snapshot.active.as_ref(),
            &snapshot.lineage,
            Some(&snapshot.approvals),
        ),
        None => (None, &empty, None),
    };
    let planning = Instant::now();
    let (plan, planned_approvals) = match &configured {
        None => (None, None),
        Some(configured) => {
            let kind = decide_catalog_transition(active, lineage, configured, preview.transition)?;
            let planned =
                plan_catalog_approvals(approvals, lineage, configured, preview.approval_ids)?;
            (Some(kind), Some(planned))
        }
    };
    phases.approvals_ms = phases.approvals_ms.saturating_add(elapsed_ms(planning));
    phases.total_ms = elapsed_ms(started);
    Ok(CatalogPreview {
        state_root_present,
        active: active.cloned(),
        configured,
        plan,
        approvals: planned_approvals,
        phases,
    })
}

/// Reads the active generation, the lineage and the approval projection of an existing state
/// root; `None` for a root without any state material.
///
/// The coordinator's ruling of 12-08 on the Lab's gaps, second slice, fix round 1: the preview
/// takes no lock of the daemon's, and reads the ledger before the State's active pointer, so an
/// activation the running daemon commits between the two reads (the ledger's record and the
/// pointer in one transaction of the state database, `GlobalLedger::append_transaction`) leaves
/// the pointer a generation ahead of the projection. Such a read is read again whole (the ledger
/// opened again, projected again, the pointer read again), at once, as the commit leaves no window
/// to wait out, up to [`PREVIEW_STATE_READS`] reads in all, within the one ledger deadline;
/// [`HostCode::CatalogActiveSourceMismatch`] is answered only when every read disagrees.
fn read_state(
    state_root: &Path,
    phases: &mut CatalogPreviewPhases,
) -> RuntimeHostResult<Option<StateSnapshot>> {
    let mut fresh = true;
    for material in STATE_MATERIALS {
        if state_root
            .join(material)
            .try_exists()
            .map_err(|_| fatal(SharedCode::StateRootInspectFailed, OPERATION))?
        {
            fresh = false;
        }
    }
    if fresh {
        return Ok(None);
    }
    let deadline = Instant::now() + PREVIEW_LEDGER_DEADLINE;
    let mut reads = 0;
    loop {
        reads += 1;
        match read_state_once(state_root, deadline, phases) {
            Err(error)
                if reads < PREVIEW_STATE_READS
                    && error.code() == HostCode::CatalogActiveSourceMismatch.as_str() => {}
            read => return read.map(Some),
        }
    }
}

/// One read of [`read_state`]: the ledger opened within `deadline`, the catalog projected from
/// it, the active pointer read and held to the projection, and the approvals projected. The time
/// of each phase is added to `phases`, so a read again counts in them.
fn read_state_once(
    state_root: &Path,
    deadline: Instant,
    phases: &mut CatalogPreviewPhases,
) -> RuntimeHostResult<StateSnapshot> {
    let reading = Instant::now();
    let ledger = GlobalLedger::open_selected(state_root, &preview_event_types(), deadline)
        .map_err(|error| catalog_ledger_error(&error))?;
    if !ledger.is_complete() {
        return Err(fatal(HostCode::PolicyStateLedgerIncomplete, OPERATION));
    }
    phases.ledger_ms = phases.ledger_ms.saturating_add(elapsed_ms(reading));
    let projecting = Instant::now();
    let database =
        actingcommand_runtime_database::RuntimeDatabase::open_existing_unchecked(state_root)
            .map_err(|error| {
                RuntimeHostError::fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{error:?}"))
            })?;
    let state = Arc::new(
        RuntimeStateStore::from_database(Arc::new(database))
            .map_err(|error| RuntimeHostError::state(&error))?,
    );
    let store = CatalogStore::open_read_only(state_root, Arc::clone(&state));
    // Startup migrates a legacy active-pointer file before it projects; a preview cannot.
    if store
        .legacy_active_pointer
        .try_exists()
        .map_err(|_| fatal(SharedCode::StateRootInspectFailed, OPERATION))?
    {
        return Err(fatal(HostCode::CatalogLegacyPointerPending, OPERATION));
    }
    let events = catalog_projection_events(ledger.head_sequence(), |query| {
        ledger
            .query(&query)
            .map_err(|error| catalog_ledger_error(&error))
    })?;
    let (current, lineage) = store.fold_catalog_events(&events)?;
    let projected = match current {
        None => None,
        Some((id, version, hash)) => {
            let loaded = store.load_generation(&hash)?;
            if loaded.generation.catalog_id() != id
                || loaded.generation.catalog_version() != version
            {
                return Err(fatal(
                    HostCode::CatalogProjectionIdentityMismatch,
                    OPERATION,
                ));
            }
            Some(loaded.generation.clone())
        }
    };
    // Tests: an activation the daemon commits between the projection and the pointer's read.
    #[cfg(test)]
    between_reads_for_test();
    let pointer = store.load_active()?.map(|catalog| catalog.generation);
    if pointer != projected {
        return Err(fatal(HostCode::CatalogActiveSourceMismatch, OPERATION));
    }
    phases.projection_ms = phases.projection_ms.saturating_add(elapsed_ms(projecting));
    let approving = Instant::now();
    let mut approval_events = ledger
        .query(&EventQuery {
            event_type: Some(EventType::ApprovalDecision),
            ..EventQuery::default()
        })
        .map_err(|error| catalog_ledger_error(&error))?;
    approval_events.sort_by_key(PersistedEvent::sequence);
    let approvals = ApprovalProjection::from_events(&approval_events, state)?;
    phases.approvals_ms = elapsed_ms(approving);
    Ok(StateSnapshot {
        active: pointer,
        lineage,
        approvals,
    })
}

/// What a test runs once on its thread, at the next read of the preview's, between the
/// projection of the ledger and the read of the active pointer.
#[cfg(test)]
type BetweenReads = Option<Box<dyn FnOnce()>>;

#[cfg(test)]
thread_local! {
    /// Fix round 1 of the coordinator's ruling of 12-08 on the Lab's gaps, second slice, test
    /// builds only: set on this thread, taken and run once by the preview's next read, between
    /// its projection of the ledger and its read of the active pointer (where a test commits an
    /// activation, as a running daemon may).
    pub(crate) static PREVIEW_BETWEEN_READS_FOR_TEST: std::cell::RefCell<BetweenReads> =
        const { std::cell::RefCell::new(None) };
}

/// Runs and clears what the thread set in [`PREVIEW_BETWEEN_READS_FOR_TEST`], if anything.
#[cfg(test)]
fn between_reads_for_test() {
    let between = PREVIEW_BETWEEN_READS_FOR_TEST.with(|hook| hook.borrow_mut().take());
    if let Some(between) = between {
        between();
    }
}
