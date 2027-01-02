// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (`contracts/policy-suspension.md`, "`actingd suspended`"): the catalog generation
//! the Runtime uses, read beside it from the state root for a report that is judged against it.
//! The report used to compose every game root again, reading and compiling every registered package;
//! the Runtime had already done so and published the result.
//!
//! The generation is the one the State's active pointer names (`policy.catalog.active`, an
//! integrity-protected document), loaded from its immutable directory as a start loads it: each
//! document against its recorded hash, the compiled catalog against the generation's. That it is the
//! one in use is checked against the ledger: the newest `catalog.activated` or `catalog.rolled_back`
//! record names it. The Runtime writes that record and the pointer in one transaction
//! (`GlobalLedger::append_transaction`), so the two agree but for an activation committed between
//! the two reads here; such a read is read again, up to [`CATALOG_IN_USE_READS`] times. Nothing is
//! written, no lock is taken, and no State row but the pointer is read.

use super::*;
use actingcommand_ledger::{
    GlobalLedgerError, LedgerReportEnd, LedgerReportOrder, LedgerReportReader, LedgerReportWalk,
};
use actingcommand_runtime_database::RuntimeDatabase;

/// How many times at most the pointer and the ledger's newest transition are read.
const CATALOG_IN_USE_READS: u32 = 3;

/// The generation the Runtime uses.
pub(crate) struct CatalogInUse {
    pub(crate) generation: CatalogGeneration,
    pub(crate) compiled: Arc<CompiledCatalog>,
    /// Its composition record (`standard-packs.json`); `None` for a generation the scheduler
    /// workbench did not compose.
    pub(crate) composition_record: Option<Vec<u8>>,
}

/// What the ledger says of the active generation.
enum NewestTransition {
    /// The identity its newest transition record names; `None` when it holds none.
    Read(Option<(String, u64, String)>),
    /// The deadline passed first.
    Unread,
}

/// The generation in use of the state root `state_root`; `None` when none is active. `deadline`
/// and `check_vm_steps` bound the ledger's reads; a deadline that passes before the ledger was
/// asked leaves the pointer's generation unchecked, and the caller's own read of the ledger, under
/// the same deadline, then reads nothing. A pointer the ledger does not agree with is
/// `catalog_active_source_mismatch`.
pub(crate) fn read_catalog_in_use(
    state_root: &Path,
    deadline: Instant,
    check_vm_steps: u32,
) -> RuntimeHostResult<Option<CatalogInUse>> {
    let database = RuntimeDatabase::open_existing_unchecked(state_root).map_err(|error| {
        RuntimeHostError::fatal(
            error.code(),
            error.operation(),
            RuntimeErrorCode::LedgerFailure,
        )
        .with_native_detail(format!("{error:?}"))
    })?;
    let database = Arc::new(database);
    let store = CatalogStore::open_read_only(
        state_root,
        Arc::new(RuntimeStateStore::reading_rows(Arc::clone(&database))),
    );
    for _ in 0..CATALOG_IN_USE_READS {
        let Some(active) = store.load_active()? else {
            return Ok(None);
        };
        let generation = active.generation;
        let agreed = match newest_transition(&database, deadline, check_vm_steps)? {
            NewestTransition::Unread => true,
            NewestTransition::Read(newest) => newest.is_some_and(|(id, version, hash)| {
                id == generation.catalog_id
                    && version == generation.catalog_version
                    && hash == generation.catalog_hash
            }),
        };
        if agreed {
            return Ok(Some(CatalogInUse {
                composition_record: store
                    .read_composed_file(&generation.catalog_hash, COMPOSITION_RECORD_FILE)?,
                generation,
                compiled: active.compiled,
            }));
        }
    }
    Err(fatal(
        HostCode::CatalogActiveSourceMismatch,
        HostLocation::LoadActiveCatalog,
    ))
}

/// The newest `catalog.activated` or `catalog.rolled_back` record of the ledger, one row of each
/// type through the event type index.
fn newest_transition(
    database: &Arc<RuntimeDatabase>,
    deadline: Instant,
    check_vm_steps: u32,
) -> RuntimeHostResult<NewestTransition> {
    let ledger_error = |error: GlobalLedgerError| catalog_ledger_error(&error);
    let Some(ledger) =
        LedgerReportReader::open(Arc::clone(database), &[], deadline, check_vm_steps)
            .map_err(ledger_error)?
    else {
        return Ok(NewestTransition::Unread);
    };
    let mut newest: Option<PersistedEvent> = None;
    for event_type in [EventType::CatalogActivated, EventType::CatalogRolledBack] {
        let end = ledger
            .walk(
                &LedgerReportWalk {
                    event_type,
                    after: newest.as_ref().map_or(0, PersistedEvent::sequence),
                    through: ledger.head_sequence(),
                    order: LedgerReportOrder::NewestFirst,
                    page_rows: 1,
                },
                &mut |page| {
                    newest = page.into_iter().next();
                    false
                },
            )
            .map_err(ledger_error)?;
        if end == LedgerReportEnd::DeadlinePassed {
            return Ok(NewestTransition::Unread);
        }
    }
    Ok(NewestTransition::Read(newest.and_then(
        |event| match event.payload() {
            EventPayload::Catalog(
                CatalogPayload::Activated(payload) | CatalogPayload::RolledBack(payload),
            ) => Some((
                payload.catalog_id().to_owned(),
                payload.catalog_version(),
                payload.catalog_hash().to_owned(),
            )),
            _ => None,
        },
    )))
}
