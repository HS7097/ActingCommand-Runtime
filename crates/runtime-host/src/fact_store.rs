// SPDX-License-Identifier: AGPL-3.0-only

//! Ledger-rebuilt fact projection shared by policy and execution boundaries.

use crate::codes::{HostCode, HostLocation};
use crate::recovery_read::{
    LedgerPages, read_event_types, read_event_types_after, read_through_head,
};
use crate::{RuntimeHostError, RuntimeHostResult};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Code, Location};
use actingcommand_contract::{
    EventActor, EventId, EventPayload, EventQuery, EventType, FactContent,
    FactInvalidationEventData, FactPayload, FactPublishedPayload, FactRecord,
    FactScalar as ContractFactScalar, FactScope, FactValue as ContractFactValue,
    GOAL_RECORDS_FACT_KEY, InstanceFactContext, InstanceFactSnapshot, RESOURCE_TARGETS_FACT_KEY,
    RuntimeErrorCode, priority_offset_task_id,
};
use actingcommand_ledger::{
    GlobalLedger, GlobalLedgerResult, LedgerCode, LedgerReadOverrun, LedgerRecordSide,
    LedgerTaggedRecord, LedgerTransactionWork, PersistedEvent, TransactionStateObservation,
    TransactionWorkError, instance_fact_state_key,
};
use actingcommand_policy::{
    CompiledCatalog, EvaluationFacts, EvaluationResources, FactComparand,
    FactScalar as PolicyFactScalar, FactValue as PolicyFactValue, InstanceSnapshot, MAX_ID_BYTES,
    MAX_PRIORITY_OFFSET_MILLI, ObservedFact, PoolSpec, PredicateSpec, PriorityOffsetOrigin,
    ProjectionComparand, ScopeSelector,
};
use actingcommand_runtime_state::{
    FACT_TOMBSTONE_NAMESPACE, FactStateObservation, PreparedFactProjection, RuntimeStateStore,
    fact_tombstone_key,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type FactIdentity = (FactScope, String);
type InvalidationIdentity = (FactScope, String, String, EventId);
type HistoricalInvalidationIdentity = (FactIdentity, String);

/// Workflow #428 S168-LB1a (since 0.12.55; `contracts/instance-fact-store.md`, "Left out of the
/// projection"): one inline record list the scheduler's projection left out for its rows, more than
/// the evaluation reads (`actingcommand_policy::MAX_OBSERVED_RECORD_LIST_ROWS`): its identity, its
/// rows, the record (the event that published it) and the instances its scope applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeftOutRecordList {
    pub(crate) scope: FactScope,
    pub(crate) fact_key: String,
    pub(crate) rows: usize,
    pub(crate) event_id: EventId,
    pub(crate) instances: Vec<String>,
}

/// The record lists one projection left out, in store order.
pub(crate) type LeftOutRecordLists = Vec<LeftOutRecordList>;

/// Workflow #422 LN-2 (`contracts/ledger-observer.md` §11.1, §11.5): the index key prefixes of
/// the instance store's tagged state, its facts and its instances' input boundaries.
pub(crate) const TAGGED_STATE_PREFIXES: [&str; 2] = ["instance_facts/", "input_boundary/"];

/// One event of the start load: the event and, for a tagged record, the index keys that name it
/// (a publication loads only those records); `None` for an event read as a trigger.
type LoadedEvent = (PersistedEvent, Option<BTreeSet<String>>);

/// Replay metadata, retained even when no fact is active for an instance.
#[derive(Clone, Default)]
struct InputInvalidationBoundaries {
    by_instance: BTreeMap<actingcommand_contract::InstanceId, [u64; 2]>,
}

impl InputInvalidationBoundaries {
    fn observe(&mut self, event: &PersistedEvent) -> RuntimeHostResult<()> {
        let index = match event.event_type() {
            EventType::InputCommitted => 0,
            EventType::InputFailed => 1,
            _ => return Ok(()),
        };
        let instance = event.links().instance_id().ok_or_else(|| {
            fact_fatal(
                HostCode::FactInputScopeMissing,
                HostLocation::ReplayFactInputBoundary,
            )
        })?;
        if !self.by_instance.contains_key(instance)
            && self.by_instance.len() >= actingcommand_policy::MAX_EVALUATION_INSTANCES
        {
            return Err(fact_fatal(
                HostCode::FactInputScopeCapacityExceeded,
                HostLocation::ReplayFactInputBoundary,
            ));
        }
        let boundary = self.by_instance.entry(*instance).or_default();
        boundary[index] = boundary[index].max(event.timestamp_unix_ms());
        Ok(())
    }

    fn check(
        &self,
        record: &FactRecord,
        instances: &[actingcommand_contract::InstanceId],
    ) -> RuntimeHostResult<()> {
        for instance in instances {
            if let Some(boundaries) = self.by_instance.get(instance) {
                for (index, event) in [EventType::InputCommitted, EventType::InputFailed]
                    .iter()
                    .enumerate()
                {
                    if record.invalidate_on.contains(event)
                        && record.observed_at_unix_ms <= boundaries[index]
                    {
                        return Err(fact_request(
                            HostCode::FactObservationPrecedesInput,
                            ContractLocation::PublishFacts,
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

fn invalidation_scope_matches(
    event: &PersistedEvent,
    instances: &[actingcommand_contract::InstanceId],
) -> bool {
    match event.links().instance_id() {
        Some(instance) => {
            instances.contains(instance)
                || (instances.is_empty()
                    && !matches!(
                        event.event_type(),
                        EventType::InputCommitted | EventType::InputFailed
                    ))
        }
        None => !matches!(
            event.event_type(),
            EventType::InputCommitted | EventType::InputFailed
        ),
    }
}

/// Workflow #498 FACT-CAP (`contracts/instance-fact-store.md`, "Capacity ledger"): the store's
/// bound follows its scopes, never one number shared by the host. Each server scope's active facts
/// are counted once, against a bound of their own, and so are each game scope's; each instance's
/// own facts against the instance's. The three add up to what one `InstanceFactSnapshot` and one
/// `InstanceFactView` hold (`MAX_FACT_RECORDS`, 256): no instance's facts, its own with its
/// server's and its game's, ever exceed them. The host's bound is the sum over its scopes, so an
/// instance added takes no room from another.
pub(crate) const MAX_SERVER_FACTS: usize = 16;
pub(crate) const MAX_GAME_FACTS: usize = 16;
pub(crate) const MAX_INSTANCE_FACTS: usize =
    actingcommand_contract::MAX_FACT_RECORDS - MAX_SERVER_FACTS - MAX_GAME_FACTS;
/// Workflow #498: an instance whose own active facts reach 80% of its bound (rounded up: 180 of
/// 224) is reported once, `fact_store_capacity_share_reached`, until it falls back under it.
pub(crate) const FACT_CAPACITY_WARNING_FACTS: usize = (MAX_INSTANCE_FACTS * 80).div_ceil(100);

/// The bound of the active facts stored under exactly `scope` (Workflow #498).
fn scope_fact_bound(scope: &FactScope) -> usize {
    match scope {
        FactScope::Instance { .. } => MAX_INSTANCE_FACTS,
        FactScope::Server { .. } => MAX_SERVER_FACTS,
        FactScope::Game { .. } => MAX_GAME_FACTS,
    }
}

/// The active facts stored under exactly `scope` (Workflow #498): the map is ordered by scope
/// first, so they are one range of it.
fn scope_fact_count<V>(active: &BTreeMap<FactIdentity, V>, scope: &FactScope) -> usize {
    active
        .range((scope.clone(), String::new())..)
        .take_while(|((stored, _), _)| stored == scope)
        .count()
}

/// Workflow #503 FACT-R (`contracts/instance-fact-store.md`, "Expiry reclamations"): the keys whose
/// writers read an expired record back (a pack schedule's edit version, the lift of remedy
/// choices, the page versions of the resource targets and of the goal records); no reclamation
/// takes one.
const RECLAIM_EXCLUDED_KEYS: [&str; 4] = [
    actingcommand_contract::PACK_SCHEDULE_FACT_KEY,
    actingcommand_contract::REMEDY_CHOICES_FACT_KEY,
    RESOURCE_TARGETS_FACT_KEY,
    GOAL_RECORDS_FACT_KEY,
];

/// Workflow #503 FACT-R (`contracts/instance-fact-store.md`, "Expiry reclamations"): what one
/// publication reclaims of its scope to take its new keys
/// ([`InstanceFactStore::plan_expiry_reclamation`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExpiryReclamation {
    scope: FactScope,
    /// The scope's bound.
    bound: usize,
    /// The records reclaimed, in the order they are reclaimed: each its key and the sequence of
    /// the `fact.published` that carried it.
    records: Vec<(String, u64)>,
    /// The scope's records the reclamation's warning drops by the ordinary rule (they list
    /// `runtime.failed`).
    dropped: usize,
    /// Fix round 1 (review F1): the keys the conditions of the active catalog read, as the plan
    /// read them; the plan made again at the warning's time reads the same.
    read_facts: Arc<CatalogReadFacts>,
}

/// Workflow #503 FACT-R fix round 1 (`contracts/instance-fact-store.md`, "Expiry reclamations";
/// review F1): the facts, by scope and key, that a condition of one compiled catalog reads: the
/// fact of every `fact`, `record_deadline` and `fact_time_reached` predicate of a task's trigger
/// and feedback stop, the fact a `fact` predicate compares with, and the fact a
/// `resource_projection` compares with, in its pool's scope. No reclamation takes one of them. The
/// host keeps the set of the active catalog, made when a catalog becomes active and replaced then;
/// without an active catalog it is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CatalogReadFacts {
    by_scope: BTreeMap<FactScope, BTreeSet<String>>,
}

impl CatalogReadFacts {
    pub(crate) fn of(catalog: &CompiledCatalog) -> Self {
        let bundle = catalog.catalog();
        let mut read = Self::default();
        for task in &bundle.tasks.tasks {
            read.add_condition(&task.trigger, &bundle.pools.pools);
            read.add_condition(&task.feedback_stop, &bundle.pools.pools);
        }
        read
    }

    /// The keys a condition reads in exactly `scope`.
    fn keys(&self, scope: &FactScope) -> Option<&BTreeSet<String>> {
        self.by_scope.get(scope)
    }

    fn insert(&mut self, scope: &ScopeSelector, key: &str) {
        self.by_scope
            .entry(store_scope(scope))
            .or_default()
            .insert(key.to_owned());
    }

    /// Every fact `predicate` reads, its nested predicates' included.
    fn add_condition(&mut self, predicate: &PredicateSpec, pools: &[PoolSpec]) {
        match predicate {
            PredicateSpec::All { predicates } | PredicateSpec::Any { predicates } => {
                for predicate in predicates {
                    self.add_condition(predicate, pools);
                }
            }
            PredicateSpec::Not { predicate } => self.add_condition(predicate, pools),
            PredicateSpec::Fact {
                scope,
                fact_key,
                value,
                ..
            } => {
                self.insert(scope, fact_key);
                if let FactComparand::Fact(reference) = value {
                    self.insert(scope, &reference.fact_key);
                }
            }
            PredicateSpec::RecordDeadline {
                scope, fact_key, ..
            }
            | PredicateSpec::FactTimeReached {
                scope, fact_key, ..
            } => self.insert(scope, fact_key),
            PredicateSpec::ResourceProjection {
                pool_id,
                value: ProjectionComparand::Fact(reference),
                ..
            } => {
                if let Some(pool) = pools.iter().find(|pool| pool.id == *pool_id) {
                    self.insert(&pool.scope, &reference.fact_key);
                }
            }
            PredicateSpec::ResourceProjection { .. }
            | PredicateSpec::Clock { .. }
            | PredicateSpec::OncePerWindow {}
            | PredicateSpec::TimelineActive { .. }
            | PredicateSpec::DependencyCompleted { .. }
            | PredicateSpec::Outcome { .. } => {}
        }
    }
}

/// The store's scope a policy scope names (the reverse of [`policy_scope`]).
fn store_scope(scope: &ScopeSelector) -> FactScope {
    match scope {
        ScopeSelector::Instance { instance_id } => FactScope::Instance {
            instance_id: instance_id.clone(),
        },
        ScopeSelector::Server { server_id } => FactScope::Server {
            server_id: server_id.clone(),
        },
        ScopeSelector::Game { game_id } => FactScope::Game {
            game_id: game_id.clone(),
        },
    }
}

impl ExpiryReclamation {
    pub(crate) fn scope(&self) -> &FactScope {
        &self.scope
    }

    pub(crate) fn bound(&self) -> usize {
        self.bound
    }

    pub(crate) fn records(&self) -> &[(String, u64)] {
        &self.records
    }

    /// The room the reclamation frees in its scope: its records and those its warning drops.
    pub(crate) fn freed(&self) -> usize {
        self.records.len() + self.dropped
    }
}

/// The policy instance facts (Workflow #313 item 4): the evaluation's `instances` read these
/// three keys from the fact store for every configured instance; the configuration only seeds
/// them at startup. The instance projection consumes them, so they are never overlaid as
/// ordinary policy facts.
pub(crate) const POLICY_INSTANCE_AVAILABLE_KEY: &str = "session.instance.available";
pub(crate) const POLICY_INSTANCE_CAPABILITIES_KEY: &str = "session.instance.capabilities";
pub(crate) const POLICY_INSTANCE_PREFERRED_TASKS_KEY: &str = "session.instance.preferred_tasks";
/// Row field of the `record_list` value of the two list-typed policy instance facts.
pub(crate) const POLICY_INSTANCE_OPERATION_FIELD: &str = "operation_id";
pub(crate) const POLICY_INSTANCE_TASK_FIELD: &str = "task_id";

pub(crate) fn is_policy_instance_fact_key(key: &str) -> bool {
    key == POLICY_INSTANCE_AVAILABLE_KEY
        || key == POLICY_INSTANCE_CAPABILITIES_KEY
        || key == POLICY_INSTANCE_PREFERRED_TASKS_KEY
}

/// The task identifier charset of the scheduling schema (`^[a-z0-9][a-z0-9._:-]*$`, 1 to
/// 128 bytes), required of the `<task_id>` of a priority offset key.
pub(crate) fn valid_priority_offset_task_id(task_id: &str) -> bool {
    !task_id.is_empty()
        && task_id.len() <= MAX_ID_BYTES
        && task_id.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || (index > 0 && matches!(byte, b'.' | b'_' | b':' | b'-'))
        })
}

/// The offset in milli a priority offset record carries: an inline integer within
/// `±MAX_PRIORITY_OFFSET_MILLI`; `None` for any other content.
pub(crate) fn priority_offset_milli(record: &FactRecord) -> Option<i32> {
    let FactContent::Inline {
        value: ContractFactValue::Integer(value),
    } = &record.content
    else {
        return None;
    };
    i32::try_from(*value)
        .ok()
        .filter(|value| (-MAX_PRIORITY_OFFSET_MILLI..=MAX_PRIORITY_OFFSET_MILLI).contains(value))
}

/// One active `session.task.<task_id>.priority_offset` record that applies to at least one
/// evaluated instance (Workflow #308 slice 4a-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActivePriorityOffset {
    pub(crate) scope: FactScope,
    pub(crate) task_id: String,
    pub(crate) offset_milli: i32,
    pub(crate) origin: PriorityOffsetOrigin,
    pub(crate) observed_at_unix_ms: u64,
    pub(crate) expires_at_unix_ms: Option<u64>,
}

/// A person (the console's User or the operator's Cli) published the offset; any other
/// publishing actor — an agent, or the Runtime itself for a record published before offsets
/// carried their request's origin — is an agent.
fn priority_offset_origin(publisher: EventActor) -> PriorityOffsetOrigin {
    match publisher {
        EventActor::User | EventActor::Cli => PriorityOffsetOrigin::User,
        _ => PriorityOffsetOrigin::Agent,
    }
}

/// Workflow #390 POOL-1: a record the Runtime itself published from a package run, a resource
/// reading (`resource_reading:`) or an adjustment of one (`resource_adjustment:`). It carries no
/// input invalidation (`contracts/resource-readings.md`); a `ledger_fact` pool takes it as its
/// base, which the next reading or adjustment of the key resets.
fn package_reading(stored: &StoredFact) -> bool {
    stored.publisher == EventActor::Runtime
        && [
            actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX,
            actingcommand_contract::RESOURCE_ADJUSTMENT_DETECTOR_PREFIX,
        ]
        .iter()
        .any(|prefix| stored.record.source_detector.starts_with(prefix))
}

fn scope_specificity(scope: &FactScope) -> u8 {
    match scope {
        FactScope::Instance { .. } => 3,
        FactScope::Server { .. } => 2,
        FactScope::Game { .. } => 1,
    }
}

/// Workflow #503 FACT-P fix round 1 (ruling 2): two records in a view's order, by the contract's
/// one comparison (`fact_view_order`: key, then scope), which the instance fact read's pages are
/// cut and checked by too.
fn view_order(left: &FactRecord, right: &FactRecord) -> std::cmp::Ordering {
    actingcommand_contract::fact_view_order(
        (left.key.as_str(), &left.scope),
        (right.key.as_str(), &right.scope),
    )
}
/// The tombstones kept in memory per scope (Workflow #498: the same rule as the active facts; a
/// scope's pending invalidations never outnumber its active facts, at most 256, so the oldest
/// written one can always go).
const MAX_RECENT_FACT_TOMBSTONES: usize = 256;

#[derive(Clone, Copy)]
enum PolicyFactConflictDisposition {
    FatalInvariant,
    RejectCaller,
}

#[derive(Clone)]
struct StoredFact {
    record: FactRecord,
    sequence: u64,
    event_id: EventId,
    scope_instances: Vec<actingcommand_contract::InstanceId>,
    /// The actor of the `fact.published` event that carried the record.
    publisher: EventActor,
    /// Workflow #522 BOOK-B4b-2: since when the key has held this content, as far back as this store
    /// followed it: the observation of the first record of an unbroken run of equal ones up to this.
    content_since_unix_ms: u64,
}

#[derive(Clone)]
struct InvalidationTombstone {
    data: FactInvalidationEventData,
    sequence: u64,
}

#[derive(Clone)]
pub(crate) struct PendingFactInvalidation {
    pub(crate) data: FactInvalidationEventData,
    published_sequence: u64,
    trigger_sequence: u64,
}

pub(crate) struct FactTransaction {
    state: PreparedFactProjection,
}

impl LedgerTransactionWork for FactTransaction {
    fn apply(
        &self,
        transaction: &actingcommand_runtime_database::RuntimeTransaction<'_, '_>,
        event: &PersistedEvent,
    ) -> Result<(), TransactionWorkError> {
        self.state
            .apply(transaction, event)
            .map_err(fact_work_error)
    }

    fn observe(
        &self,
        transaction: &actingcommand_runtime_database::RuntimeTransaction<'_, '_>,
    ) -> Result<TransactionStateObservation, TransactionWorkError> {
        self.state
            .observe(transaction)
            .map(|value| match value {
                FactStateObservation::Applied => TransactionStateObservation::Applied,
                FactStateObservation::Unchanged => TransactionStateObservation::Unchanged,
                FactStateObservation::Unknown => TransactionStateObservation::Unknown,
            })
            .map_err(fact_work_error)
    }
}

fn fact_work_error(error: actingcommand_runtime_state::RuntimeStateError) -> TransactionWorkError {
    TransactionWorkError {
        code: error.code(),
        operation: error.operation(),
        fatal: error.is_fatal(),
        detail: error.to_string(),
    }
}

fn fact_state_error(error: actingcommand_runtime_state::RuntimeStateError) -> RuntimeHostError {
    RuntimeHostError::state(&error).with_native_detail(error.to_string())
}

pub(crate) fn fact_transaction_error(
    error: actingcommand_ledger::GlobalLedgerError,
) -> RuntimeHostError {
    if let Some(work) = error.rolled_back_work() {
        let mapped = if work.fatal {
            RuntimeHostError::relayed_fatal(
                work.code,
                work.operation,
                RuntimeErrorCode::RuntimeHalted,
            )
        } else {
            RuntimeHostError::relayed_request(
                work.code,
                work.operation,
                RuntimeErrorCode::InvalidRequest,
            )
        };
        mapped.with_native_detail(work.detail.clone())
    } else {
        RuntimeHostError::relayed_fatal(
            error.code(),
            error.operation(),
            RuntimeErrorCode::LedgerFailure,
        )
        .with_native_detail(format!("{error}; detail={:?}", error.detail()))
    }
}

/// Incident 12-27: a failed read of [`InstanceFactStore::active_records_at`]. A read the writer did
/// not answer in time, or stopped at its budget, fails only the request that projects the facts at a
/// position, with the ledger's code; any other failure stays the fatal `fact_store_query_failed`,
/// with the ledger's own failure as its cause.
fn fact_history_read_error(error: &actingcommand_ledger::GlobalLedgerError) -> RuntimeHostError {
    crate::host::tolerant_ledger_read_error(error, HostLocation::ProjectFactHistory, || {
        fact_fatal(
            HostCode::FactStoreQueryFailed,
            HostLocation::ProjectFactHistory,
        )
    })
}

/// Workflow #285 R3 (`contracts/instance-fact-store.md`, "History without some records"): the
/// records that tell the facts at the position asked for were reclaimed. It fails only what asked;
/// `ask_from` is a position to ask from instead.
fn fact_history_reclaimed(ask_from: u64) -> RuntimeHostError {
    fact_request(
        HostCode::FactHistoryReclaimed,
        HostLocation::ProjectFactHistory,
    )
    .with_outcome_values(|outcome| outcome.ledger_sequence(ask_from))
}

/// Workflow #285 R3: a failed read of what the ledger says of its reclaimed records, made on a
/// connection of its own and never the writer's failure: it fails only what asked, with the ledger's
/// code.
fn reclaimed_read_error(error: &actingcommand_ledger::GlobalLedgerError) -> RuntimeHostError {
    RuntimeHostError::relayed_request(
        error.code(),
        HostLocation::ProjectFactHistory.as_str(),
        RuntimeErrorCode::RuntimeUnavailable,
    )
    .with_native_detail(format!("{error}; detail={:?}", error.detail()))
}

/// Workflow #285 R3: whether `event_type` is an input's result, of which no reclaiming takes a record
/// (`contracts/ledger-observer.md` §11.12): a boundary is always whole. Of no other type is that said
/// here: what a reclaiming takes of it may change, and what an earlier one took stays gone.
fn is_input_result(event_type: EventType) -> bool {
    matches!(
        event_type,
        EventType::InputCommitted | EventType::InputFailed
    )
}

/// Workflow #285 R3: on which side of `position` the trigger lies that `tombstone` names, whose record
/// was published at `published` and is active at `position` by all that was read.
fn trigger_side(
    ledger: &GlobalLedger,
    published: u64,
    tombstone: &InvalidationTombstone,
    position: u64,
) -> RuntimeHostResult<LedgerRecordSide> {
    // Before a publication is appended, in the same hold of the fact write gate, the store follows the
    // ledger through the one before it and writes what a trigger there dropped. So with two of them
    // between `position` and this `fact.invalidated`, the trigger came after the first.
    let later = LedgerPages::new(
        ledger,
        EventQuery {
            event_type: Some(EventType::FactPublished),
            ..EventQuery::default()
        },
        position,
        tombstone.sequence.saturating_sub(1),
        2,
    )
    .next_page()
    .map_err(|error| fact_history_read_error(&error))?;
    if later.is_some_and(|publications| publications.len() == 2) {
        return Ok(LedgerRecordSide::After);
    }
    ledger
        .record_side(
            &tombstone.data.invalidated_by_event_id,
            (published, tombstone.sequence),
            position,
        )
        .map_err(|error| reclaimed_read_error(&error))
}

/// Workflow #285 R3: the records the facts at `position` are made of, in ledger order: the fact
/// records, the input results, and the records of every type a published fact lists in
/// `invalidate_on`, from the first that lists it on. No other record changes a fact. LN-5 (#422,
/// LEAN-L §3.3): each type is read on its own index, page by page.
fn history_events(ledger: &GlobalLedger, position: u64) -> GlobalLedgerResult<Vec<PersistedEvent>> {
    let page_events = ledger.history_page_events();
    let mut events = read_event_types(
        ledger,
        &[EventType::FactPublished, EventType::FactInvalidated],
        position,
        page_events,
    )?;
    let mut triggers = vec![(EventType::InputCommitted, 0), (EventType::InputFailed, 0)];
    for event in &events {
        if let EventPayload::Fact(FactPayload::Published(payload)) = event.payload() {
            for event_type in &payload.record().invalidate_on {
                if triggers.iter().all(|(known, _)| known != event_type) {
                    triggers.push((*event_type, event.sequence()));
                }
            }
        }
    }
    for (event_type, listed_at) in triggers {
        events.extend(read_event_types_after(
            ledger,
            &[event_type],
            listed_at,
            position,
            page_events,
        )?);
    }
    events.sort_by_key(PersistedEvent::sequence);
    Ok(events)
}

#[cfg(test)]
thread_local! {
    /// Incident 12-27, tests: the hook around the next read, on this thread, of the ledger's head
    /// for the facts at an earlier position ([`InstanceFactStore::active_records_at`]).
    pub(crate) static AROUND_FACT_HISTORY_HEAD_READ: crate::host::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
    /// Incident 12-27, tests: the hook around its read of the records after that.
    pub(crate) static AROUND_FACT_HISTORY_RECORDS_READ: crate::host::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
}

fn original_at(ledger: &GlobalLedger, sequence: u64) -> RuntimeHostResult<PersistedEvent> {
    // Incident 12-27 (`contracts/ledger-observer.md` §9.1): the store cannot go on without the
    // record, so a busy writer makes the read late, not failed.
    let _waits = ledger.waive_reply_limit_on_this_thread();
    let mut events = ledger
        .query(EventQuery {
            from_sequence: Some(sequence),
            to_sequence: Some(sequence),
            ..EventQuery::default()
        })
        .map_err(fact_transaction_error)?;
    if events.len() != 1 {
        return Err(fact_fatal(
            HostCode::FactProjectionSourceMissing,
            HostLocation::ReadFactSource,
        ));
    }
    Ok(events.remove(0))
}

/// The tombstone the State projection holds of `source_snapshot_id` of `key` in `scope`, checked
/// against the `fact.invalidated` it was written from; `None` when that snapshot was not invalidated.
fn persisted_tombstone(
    state: &RuntimeStateStore,
    ledger: &GlobalLedger,
    scope: &FactScope,
    key: &str,
    source_snapshot_id: &str,
) -> RuntimeHostResult<Option<InvalidationTombstone>> {
    let entry_key = fact_tombstone_key(scope, key, source_snapshot_id).map_err(fact_state_error)?;
    let Some(entry) = state
        .read_projection_entry(FACT_TOMBSTONE_NAMESPACE, &entry_key)
        .map_err(fact_state_error)?
    else {
        return Ok(None);
    };
    // Workflow #285 R3: no reclaiming takes this record, however old it is
    // (`contracts/ledger-observer.md` §11.12): without it the read below stops the Runtime.
    let original = original_at(ledger, entry.ledger_sequence())?;
    state
        .verify_fact_projection_entry(&entry, &original)
        .map_err(fact_state_error)?;
    let data =
        serde_json::from_slice::<FactInvalidationEventData>(entry.payload()).map_err(|_| {
            fact_fatal(
                HostCode::FactTombstoneProjectionInvalid,
                HostLocation::ReadFactTombstone,
            )
        })?;
    if &data.scope != scope || data.key != key || data.source_snapshot_id != source_snapshot_id {
        return Err(fact_fatal(
            HostCode::FactTombstoneProjectionIdentityMismatch,
            HostLocation::ReadFactTombstone,
        ));
    }
    Ok(Some(InvalidationTombstone {
        data,
        sequence: entry.ledger_sequence(),
    }))
}

/// Workflow #285: the `fact.invalidated` that ended the reading `publication` holds of its key, which
/// the State's tombstone of it names; `None` while none was written.
fn end_of_reading(
    ledger: &GlobalLedger,
    state: &RuntimeStateStore,
    publication: &LedgerTaggedRecord,
) -> RuntimeHostResult<Option<PersistedEvent>> {
    let EventPayload::Fact(FactPayload::Published(payload)) = publication.event.payload() else {
        return Ok(None);
    };
    let Some(record) = payload
        .records()
        .find(|record| instance_fact_state_key(&record.scope, &record.key) == publication.key)
    else {
        return Ok(None);
    };
    persisted_tombstone(
        state,
        ledger,
        &record.scope,
        &record.key,
        &record.source_snapshot_id,
    )?
    .map(|tombstone| original_at(ledger, tombstone.sequence))
    .transpose()
}

#[derive(Default)]
struct HistoricalFactProjection {
    active: BTreeMap<FactIdentity, (FactRecord, u64, EventId)>,
    scope_instances: BTreeMap<FactIdentity, Vec<actingcommand_contract::InstanceId>>,
    publishers: BTreeMap<FactIdentity, EventActor>,
    invalidated: BTreeMap<HistoricalInvalidationIdentity, FactInvalidationEventData>,
    input_boundaries: InputInvalidationBoundaries,
    /// Workflow #285 R3: for a ledger that may be without some of its records, the position from which
    /// on it has every fact record (`GlobalLedger::facts_kept_from`), 0 when no fact record is gone;
    /// `None` for one that has every record, where each record must fit the ones before it. Of the
    /// fact records through it each key's last `fact.published` and its last `fact.invalidated` are
    /// always there, so from it on what is active is the newest reading of its key.
    kept_from: Option<u64>,
    /// By key, the snapshot that was replaced last: the one a publication found active. Asked only
    /// where no fact record is gone.
    replaced: BTreeMap<FactIdentity, String>,
    /// Workflow #285 R3: the snapshots that a trigger through `kept_from` dropped here and whose own
    /// `fact.invalidated` was not read: a later record of the key may be gone, and the trigger have
    /// dropped that one.
    supposed: BTreeSet<HistoricalInvalidationIdentity>,
}

impl HistoricalFactProjection {
    /// The facts at `position`, of `events`, its [`history_events`]. Workflow #285 R3
    /// (`contracts/instance-fact-store.md`, "History without some records"): where the ledger is
    /// without some records, they are the facts it would tell with all of them, or the position is
    /// refused ([`fact_history_reclaimed`]).
    fn at(
        ledger: &GlobalLedger,
        state: &RuntimeStateStore,
        position: u64,
        events: &[PersistedEvent],
    ) -> RuntimeHostResult<Self> {
        // Asked after the records were read, so a fact that was gone by then lies before it.
        let kept_from = ledger
            .facts_kept_from()
            .map_err(|error| reclaimed_read_error(&error))?;
        if let Some(kept_from) = kept_from
            && position < kept_from
        {
            return Err(fact_history_reclaimed(kept_from));
        }
        let mut history = Self {
            kept_from,
            ..Self::default()
        };
        for event in events {
            history.replay(event)?;
        }
        if kept_from.is_some() {
            history.drop_by_reclaimed_triggers(ledger, state, position)?;
        }
        Ok(history)
    }

    /// Workflow #285 R3: whether a newer reading of a key than the active one may be gone before the
    /// record at `sequence`: through `kept_from`, where of a key's publications only the last is sure to
    /// be there. A record that does not fit the active reading fits the one that is gone then, and is no
    /// damage. After `kept_from` it is, as in a ledger with every record: what is active from there on
    /// is the newest reading of its key, however long ago it was published.
    fn earlier_may_be_gone(&self, sequence: u64) -> bool {
        self.kept_from
            .is_some_and(|kept_from| sequence <= kept_from)
    }

    fn replay(&mut self, event: &PersistedEvent) -> RuntimeHostResult<()> {
        match event.payload() {
            EventPayload::Fact(FactPayload::Published(payload)) => {
                self.input_boundaries
                    .check(payload.record(), payload.scope_instances())
                    .map_err(|_| {
                        fact_fatal(
                            HostCode::FactObservationPrecedesInput,
                            HostLocation::ProjectFactHistory,
                        )
                    })?;
                for record in payload.records() {
                    self.publish(record.clone(), event.sequence(), *event.event_id())?;
                    self.scope_instances.insert(
                        (record.scope.clone(), record.key.clone()),
                        payload.scope_instances().to_vec(),
                    );
                    self.publishers.insert(
                        (record.scope.clone(), record.key.clone()),
                        event.origin().actor(),
                    );
                }
                Ok(())
            }
            EventPayload::Fact(FactPayload::Invalidated(payload)) => {
                let data = payload.invalidation();
                if self.kept_from.is_some() {
                    return self.take_invalidation(data, event.sequence());
                }
                let identity = (
                    (data.scope.clone(), data.key.clone()),
                    data.source_snapshot_id.clone(),
                );
                // Workflow #384 D2-S3: an adjustment's invalidation is derived from no trigger
                // event; it applies where it stands. Workflow #503 FACT-R: so does an expiry
                // reclamation of the active record.
                if !self.invalidated.contains_key(&identity)
                    && (actingcommand_contract::is_adjustment_invalidation(data)
                        || self.active.get(&identity.0).is_some_and(|(record, _, _)| {
                            actingcommand_contract::is_expiry_reclamation(data, record)
                        }))
                {
                    return self.invalidate(data.clone());
                }
                if self.invalidated.get(&identity) != Some(data) {
                    return Err(fact_fatal(
                        SharedCode::FactInvalidationSourceMismatch,
                        HostLocation::ProjectFactHistory,
                    ));
                }
                Ok(())
            }
            _ => {
                self.input_boundaries.observe(event)?;
                let invalidations = self
                    .active
                    .values()
                    .filter(|(record, _, _)| {
                        record.invalidate_on.contains(&event.event_type())
                            && invalidation_scope_matches(
                                event,
                                self.scope_instances
                                    .get(&(record.scope.clone(), record.key.clone()))
                                    .map_or(&[], Vec::as_slice),
                            )
                    })
                    .map(|(record, _, _)| FactInvalidationEventData {
                        scope: record.scope.clone(),
                        key: record.key.clone(),
                        source_snapshot_id: record.source_snapshot_id.clone(),
                        invalidated_at_unix_ms: event.timestamp_unix_ms(),
                        invalidated_by_event_id: *event.event_id(),
                        invalidated_by_event_type: event.event_type(),
                    })
                    .collect::<Vec<_>>();
                for invalidation in invalidations {
                    if self.earlier_may_be_gone(event.sequence()) {
                        self.supposed.insert((
                            (invalidation.scope.clone(), invalidation.key.clone()),
                            invalidation.source_snapshot_id.clone(),
                        ));
                    }
                    self.invalidate(invalidation)?;
                }
                Ok(())
            }
        }
    }

    fn publish(
        &mut self,
        record: FactRecord,
        sequence: u64,
        event_id: EventId,
    ) -> RuntimeHostResult<()> {
        record.validate().map_err(|_| {
            fact_fatal(
                HostCode::FactRecordInvalid,
                HostLocation::ProjectFactHistory,
            )
        })?;
        let identity = (record.scope.clone(), record.key.clone());
        let snapshot = (identity.clone(), record.source_snapshot_id.clone());
        if self.invalidated.contains_key(&snapshot) {
            // Workflow #285 R3: a snapshot that ended is never published again. What a trigger dropped
            // here by supposition had been replaced by then: it dropped the record that is gone.
            if !self.supposed.remove(&snapshot) {
                return Err(fact_fatal(
                    HostCode::FactSourceSnapshotRepublished,
                    HostLocation::ProjectFactHistory,
                ));
            }
            self.invalidated.remove(&snapshot);
        }
        if let Some((existing, _, existing_event_id)) = self.active.get(&identity)
            && existing.source_snapshot_id == record.source_snapshot_id
        {
            if existing == &record && existing_event_id == &event_id {
                return Ok(());
            }
            // Workflow #285 R3: between two publications of one snapshot another record of the key was
            // active. Where that may be gone, this one replaces the earlier as it did that other.
            if !self.earlier_may_be_gone(sequence) {
                return Err(fact_fatal(
                    HostCode::FactSourceSnapshotIdentityConflict,
                    HostLocation::ProjectFactHistory,
                ));
            }
        }
        // Workflow #498: what the ledger holds is replayed up to what one snapshot can hold per
        // scope; a publication never took more (a store before 0.12.76 held 256 in all). Workflow
        // #285 R3: where not every fact record is kept, one may still stand here whose end is gone,
        // until the latest record of its key.
        if !self.active.contains_key(&identity)
            && !self.earlier_may_be_gone(sequence)
            && scope_fact_count(&self.active, &identity.0)
                >= actingcommand_contract::MAX_FACT_RECORDS
        {
            return Err(fact_fatal(
                HostCode::FactStoreCapacityExceeded,
                HostLocation::ProjectFactHistory,
            ));
        }
        if let Some((replaced, _, _)) = self
            .active
            .insert(identity.clone(), (record, sequence, event_id))
        {
            self.replaced.insert(identity, replaced.source_snapshot_id);
        }
        Ok(())
    }

    /// Workflow #285 R3: the `fact.invalidated` at `sequence` of a ledger that may be without the
    /// trigger it names and, through `kept_from`, without the publication it names. It stands for
    /// itself:
    /// - the record it names is dropped. Another trigger may have dropped it here already, which came
    ///   later than the one that is gone; this record says which was the first. Through `kept_from`
    ///   the active record can be an earlier publication of the snapshot, which need not list the
    ///   trigger: that one was replaced, and the later one is gone;
    /// - another active record of the key stays: it is the newer of the two. Where it is not, the record
    ///   this names was published after it and is gone, so it was not the key's last `fact.published`:
    ///   that one came later still, is there and replaces the active one by `kept_from`, the first
    ///   position that is told.
    ///
    /// Where no fact record is gone, the record it names is active, or a trigger or the next
    /// publication of its key took it away here. One that nothing accounts for is damage then, as in a
    /// ledger with every record.
    fn take_invalidation(
        &mut self,
        data: &FactInvalidationEventData,
        sequence: u64,
    ) -> RuntimeHostResult<()> {
        let identity = (data.scope.clone(), data.key.clone());
        let named = (identity.clone(), data.source_snapshot_id.clone());
        if self
            .active
            .get(&identity)
            .is_some_and(|(active, _, _)| active.source_snapshot_id == data.source_snapshot_id)
        {
            if !self.earlier_may_be_gone(sequence) {
                return self.invalidate(data.clone());
            }
            self.drop_record(&identity);
        } else if self.kept_from == Some(0)
            && !self.invalidated.contains_key(&named)
            && self.replaced.get(&identity) != Some(&data.source_snapshot_id)
        {
            return Err(fact_fatal(
                SharedCode::FactInvalidationSourceMismatch,
                HostLocation::ProjectFactHistory,
            ));
        }
        self.supposed.remove(&named);
        self.invalidated.insert(named, data.clone());
        Ok(())
    }

    /// Workflow #285 R3: drops the records a reclaimed trigger dropped at `position` or before it and
    /// whose `fact.invalidated` was written only after it, so that nothing read through `position` says
    /// so. Their State tombstones name that record and the trigger, and the ledger tells on which side
    /// of `position` the trigger lay; where it cannot, neither answer is known and the position is
    /// refused. Every record that lists another type than the input results is looked up, whatever a
    /// reclaiming takes today: a trigger that is there tells its side itself.
    fn drop_by_reclaimed_triggers(
        &mut self,
        ledger: &GlobalLedger,
        state: &RuntimeStateStore,
        position: u64,
    ) -> RuntimeHostResult<()> {
        let mut dropped = Vec::new();
        for (identity, (record, published, _)) in &self.active {
            if record
                .invalidate_on
                .iter()
                .all(|event_type| is_input_result(*event_type))
            {
                continue;
            }
            let Some(tombstone) = persisted_tombstone(
                state,
                ledger,
                &record.scope,
                &record.key,
                &record.source_snapshot_id,
            )?
            else {
                continue;
            };
            // An adjustment's and an expiry reclamation's trigger drops nothing: the record it names
            // applies where it stands. An input that dropped the record was read.
            let trigger = tombstone.data.invalidated_by_event_type;
            if !record.invalidate_on.contains(&trigger) || is_input_result(trigger) {
                continue;
            }
            match trigger_side(ledger, *published, &tombstone, position)? {
                LedgerRecordSide::Through => dropped.push(identity.clone()),
                LedgerRecordSide::After => {}
                LedgerRecordSide::Unknown => {
                    return Err(fact_history_reclaimed(tombstone.sequence));
                }
            }
        }
        for identity in &dropped {
            self.drop_record(identity);
        }
        Ok(())
    }

    fn drop_record(&mut self, identity: &FactIdentity) {
        self.active.remove(identity);
        self.scope_instances.remove(identity);
        self.publishers.remove(identity);
    }

    fn invalidate(&mut self, data: FactInvalidationEventData) -> RuntimeHostResult<()> {
        let identity = (data.scope.clone(), data.key.clone());
        let invalidation_identity = (identity.clone(), data.source_snapshot_id.clone());
        if let Some(existing) = self.invalidated.get(&invalidation_identity) {
            if existing != &data {
                return Err(fact_fatal(
                    SharedCode::FactInvalidationIdentityConflict,
                    HostLocation::ProjectFactHistory,
                ));
            }
            return Ok(());
        }
        let (active, _, _) = self.active.get(&identity).ok_or_else(|| {
            fact_fatal(
                HostCode::FactInvalidationTargetMissing,
                HostLocation::ProjectFactHistory,
            )
        })?;
        if active.source_snapshot_id != data.source_snapshot_id
            || !(active
                .invalidate_on
                .contains(&data.invalidated_by_event_type)
                || actingcommand_contract::is_adjustment_invalidation(&data)
                || actingcommand_contract::is_expiry_reclamation(&data, active))
        {
            return Err(fact_fatal(
                SharedCode::FactInvalidationTargetMismatch,
                HostLocation::ProjectFactHistory,
            ));
        }
        self.drop_record(&identity);
        self.invalidated.insert(invalidation_identity, data);
        Ok(())
    }

    fn records(self) -> Vec<FactRecord> {
        self.active
            .into_values()
            .map(|(record, _, _)| record)
            .collect()
    }
}

#[derive(Clone)]
pub(crate) struct InstanceFactStore {
    active: BTreeMap<FactIdentity, StoredFact>,
    latest_observed: BTreeMap<FactIdentity, u64>,
    input_boundaries: InputInvalidationBoundaries,
    invalidated: BTreeMap<(FactIdentity, String), InvalidationTombstone>,
    pending: BTreeMap<InvalidationIdentity, PendingFactInvalidation>,
    last_sequence: u64,
    state: Arc<RuntimeStateStore>,
    /// Workflow #498: the instances (aliases) whose own active facts were reported at or past the
    /// warning share and have not fallen back under it since; in memory only.
    capacity_warned: BTreeSet<String>,
}

impl InstanceFactStore {
    /// The live store's active records, only when it has replayed exactly through
    /// `ledger_position` (Workflow #317 item E); `None` sends the caller to
    /// `active_records_at`, which replays the ledger's fact records for any other position.
    pub(crate) fn active_records_if_at(&self, ledger_position: u64) -> Option<Vec<FactRecord>> {
        (ledger_position != 0 && ledger_position == self.last_sequence).then(|| {
            self.active
                .values()
                .map(|stored| stored.record.clone())
                .collect()
        })
    }

    /// The facts at `ledger_position`, as [`HistoricalFactProjection::at`] tells them; `state` is the
    /// State store of the ledger.
    pub(crate) fn active_records_at(
        ledger: &GlobalLedger,
        state: &RuntimeStateStore,
        ledger_position: u64,
    ) -> RuntimeHostResult<Vec<FactRecord>> {
        let latest = {
            #[cfg(test)]
            let _around = crate::host::around_read_for_test(&AROUND_FACT_HISTORY_HEAD_READ);
            ledger.latest_sequence()
        }
        .map_err(|error| fact_history_read_error(&error))?;
        if ledger_position == 0 || ledger_position > latest {
            return Err(fact_fatal(
                HostCode::FactLedgerPositionInvalid,
                HostLocation::ProjectFactHistory,
            ));
        }
        let events = {
            #[cfg(test)]
            let _around = crate::host::around_read_for_test(&AROUND_FACT_HISTORY_RECORDS_READ);
            history_events(ledger, ledger_position)
        }
        .map_err(|error| fact_history_read_error(&error))?;
        HistoricalFactProjection::at(ledger, state, ledger_position, &events)
            .map(HistoricalFactProjection::records)
    }

    /// Workflow #285 R3, tests: the facts at `ledger_position` by the replay of every record of a
    /// ledger that has them all, as they were told before only some of them were read.
    #[cfg(test)]
    pub(crate) fn active_records_by_every_record_for_test(
        ledger: &GlobalLedger,
        ledger_position: u64,
    ) -> RuntimeHostResult<Vec<FactRecord>> {
        let events = ledger
            .query(EventQuery {
                to_sequence: Some(ledger_position),
                ..EventQuery::default()
            })
            .map_err(fact_transaction_error)?;
        let mut history = HistoricalFactProjection::default();
        for event in &events {
            history.replay(event)?;
        }
        Ok(history.records())
    }

    fn empty(state: Arc<RuntimeStateStore>) -> Self {
        Self {
            active: BTreeMap::new(),
            latest_observed: BTreeMap::new(),
            input_boundaries: InputInvalidationBoundaries::default(),
            invalidated: BTreeMap::new(),
            pending: BTreeMap::new(),
            last_sequence: 0,
            state,
            capacity_warned: BTreeSet::new(),
        }
    }

    /// Workflow #422 LN-2 (`contracts/ledger-observer.md` §11.3, §11.5; LEAN-L §3.2 step 5): the
    /// store as replaying the whole ledger would leave it, loaded from the tagged state instead.
    /// The index names each key's latest record: a fact's latest publication or invalidation and
    /// each instance's latest `input.committed` and `input.failed`. For each loaded publication
    /// the first later event that would have invalidated it is read through the type index (an
    /// input type only when an instance's boundary of that type lies after the publication), so
    /// a fact whose invalidation was not written yet becomes the pending invalidation replay
    /// makes. Today's reducer then applies the records and the triggers in ledger order. The
    /// `latest_observed` of a key whose latest record is an invalidation is its invalidation time.
    ///
    /// Workflow #285: a key's latest record can be the `fact.invalidated` of an older reading, written
    /// after the publication of the newer one (`LedgerTaggedState::overtaken`). Then that publication
    /// is loaded as well, or, when its own `fact.invalidated` lies between the two, that record.
    ///
    /// Since 0.12.206 the ledger's read budget does not stop the first read of the tagged state of an
    /// opened ledger (`GlobalLedger::tagged_state`), which this is; `overrun` is set to how long it took
    /// when that was the budget or longer.
    pub(crate) fn recover_timed(
        ledger: &GlobalLedger,
        state: Arc<RuntimeStateStore>,
        overrun: &mut Option<LedgerReadOverrun>,
    ) -> RuntimeHostResult<Self> {
        let tagged = ledger
            .tagged_state(&TAGGED_STATE_PREFIXES)
            .map_err(tagged_state_error)?;
        *overrun = tagged.overrun;
        let through = tagged.through_sequence;
        let mut records = tagged.records;
        for overtaken in tagged.overtaken {
            records.push(match end_of_reading(ledger, &state, &overtaken)? {
                Some(event) => LedgerTaggedRecord {
                    key: overtaken.key,
                    event,
                },
                None => overtaken,
            });
        }
        let mut events = BTreeMap::<u64, LoadedEvent>::new();
        for record in records {
            events
                .entry(record.event.sequence())
                .or_insert_with(|| (record.event, Some(BTreeSet::new())))
                .1
                .get_or_insert_with(BTreeSet::new)
                .insert(record.key);
        }
        for trigger in first_triggers(ledger, &events, through)? {
            events.entry(trigger.sequence()).or_insert((trigger, None));
        }
        let mut store = Self::empty(state);
        for (event, named) in events.values() {
            store.load_event(event, named.as_ref(), ledger)?;
        }
        if through > 0 {
            store.advance(through, HostLocation::RecoverFactStore)?;
        }
        Ok(store)
    }

    /// One event of the start load through today's reducer: a tagged publication loads only the
    /// records its index keys name; a loaded invalidation sets its key's `latest_observed`.
    fn load_event(
        &mut self,
        event: &PersistedEvent,
        named: Option<&BTreeSet<String>>,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<()> {
        match event.payload() {
            EventPayload::Fact(FactPayload::Published(payload)) => {
                self.replay_publication(event, payload, named, ledger)
            }
            EventPayload::Fact(FactPayload::Invalidated(payload)) => {
                self.replay_event(event, ledger)?;
                let data = payload.invalidation();
                self.latest_observed
                    .entry((data.scope.clone(), data.key.clone()))
                    .and_modify(|at| *at = (*at).max(data.invalidated_at_unix_ms))
                    .or_insert(data.invalidated_at_unix_ms);
                Ok(())
            }
            _ => self.replay_event(event, ledger),
        }
    }

    /// Tests: [`Self::recover_timed`] of which nobody asks how long it took.
    #[cfg(test)]
    pub(crate) fn recover(
        ledger: &GlobalLedger,
        state: Arc<RuntimeStateStore>,
    ) -> RuntimeHostResult<Self> {
        Self::recover_timed(ledger, state, &mut None)
    }

    /// Workflow #422 LN-2, tests: the store replaying every event of the ledger, as the start
    /// built it before LN-2; the tagged load must equal it.
    #[cfg(test)]
    pub(crate) fn replay_for_test(
        ledger: &GlobalLedger,
        state: Arc<RuntimeStateStore>,
    ) -> RuntimeHostResult<Self> {
        let events =
            read_through_head(ledger, &EventQuery::default()).map_err(fact_transaction_error)?;
        let mut store = Self::empty(state);
        for event in &events {
            store.replay_event(event, ledger)?;
        }
        Ok(store)
    }

    /// Workflow #422 LN-2, tests: what the tagged load must reproduce (§11.3): the active records
    /// with their sources, `latest_observed`, the input boundaries, the latest tombstone of each
    /// key without an active record, the pending invalidations and the position.
    #[cfg(test)]
    pub(crate) fn view_for_test(&self) -> FactStoreView {
        let mut tombstones = BTreeMap::<FactIdentity, (FactInvalidationEventData, u64)>::new();
        for ((identity, _), tombstone) in &self.invalidated {
            if self.active.contains_key(identity)
                || tombstones
                    .get(identity)
                    .is_some_and(|(_, sequence)| *sequence >= tombstone.sequence)
            {
                continue;
            }
            tombstones.insert(
                identity.clone(),
                (tombstone.data.clone(), tombstone.sequence),
            );
        }
        FactStoreView {
            active: self
                .active
                .values()
                .map(|stored| ActiveFactView {
                    record: stored.record.clone(),
                    sequence: stored.sequence,
                    event_id: stored.event_id,
                    scope_instances: stored.scope_instances.clone(),
                    publisher: stored.publisher,
                })
                .collect(),
            latest_observed: self.latest_observed.clone(),
            input_boundaries: self.input_boundaries.by_instance.clone(),
            tombstones,
            pending: self
                .pending
                .values()
                .map(|pending| {
                    (
                        pending.data.clone(),
                        pending.published_sequence,
                        pending.trigger_sequence,
                    )
                })
                .collect(),
            last_sequence: self.last_sequence,
        }
    }

    pub(crate) fn synchronize(&mut self, ledger: &GlobalLedger) -> RuntimeHostResult<()> {
        let from_sequence = self.last_sequence.checked_add(1).ok_or_else(|| {
            fact_fatal(
                HostCode::FactSequenceOverflow,
                HostLocation::SynchronizeFactStore,
            )
        })?;
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): the store follows the ledger or is
        // of no use, so its reads wait for a busy writer as the append before them did.
        let _waits = ledger.waive_reply_limit_on_this_thread();
        // LN-5 (#422, LEAN-L §3.3): the records since the last synchronization are read from the
        // store page by page at the head, never as one command over all of them.
        let events = read_through_head(
            ledger,
            &EventQuery {
                from_sequence: Some(from_sequence),
                ..EventQuery::default()
            },
        )
        .map_err(|error| {
            fact_fatal(
                HostCode::FactStoreSyncFailed,
                HostLocation::SynchronizeFactStore,
            )
            .with_caused_by(crate::host::ledger_cause(&error))
        })?;
        for event in events {
            self.replay_event(&event, ledger)?;
        }
        Ok(())
    }

    pub(crate) fn pending_invalidations(&self) -> Vec<PendingFactInvalidation> {
        self.pending.values().cloned().collect()
    }

    pub(crate) fn prepare_invalidation(
        &self,
        ledger: &GlobalLedger,
        pending: &PendingFactInvalidation,
    ) -> RuntimeHostResult<FactTransaction> {
        let published = original_at(ledger, pending.published_sequence)?;
        let trigger = original_at(ledger, pending.trigger_sequence)?;
        let state = self
            .state
            .prepare_fact_projection(&pending.data, published, trigger)
            .map_err(fact_state_error)?;
        Ok(FactTransaction { state })
    }

    /// Workflow #384 D2-S3 (D2 model §3.6): the `fact.invalidated` that drops `key`'s active
    /// record in `scope`, published at ledger sequence `base_sequence`, because the operation
    /// of the step whose `task.step_finished` is the event at `trigger_sequence` changed the
    /// fact and no reading of it followed. `None` when the key has no active record or another
    /// record than that one; the record must have been published before the trigger.
    pub(crate) fn prepare_adjustment_invalidation(
        &self,
        ledger: &GlobalLedger,
        scope: &FactScope,
        key: &str,
        base_sequence: u64,
        trigger_sequence: u64,
    ) -> RuntimeHostResult<Option<(FactInvalidationEventData, FactTransaction)>> {
        let Some(stored) = self
            .active
            .get(&(scope.clone(), key.to_owned()))
            .filter(|stored| stored.sequence == base_sequence)
        else {
            return Ok(None);
        };
        let trigger = original_at(ledger, trigger_sequence)?;
        let data = FactInvalidationEventData {
            scope: scope.clone(),
            key: key.to_owned(),
            source_snapshot_id: stored.record.source_snapshot_id.clone(),
            invalidated_at_unix_ms: trigger.timestamp_unix_ms(),
            invalidated_by_event_id: *trigger.event_id(),
            invalidated_by_event_type: trigger.event_type(),
        };
        if stored.sequence >= trigger_sequence
            || !actingcommand_contract::is_adjustment_invalidation(&data)
        {
            return Err(fact_fatal(
                SharedCode::FactInvalidationTargetMismatch,
                HostLocation::CommitFactInvalidation,
            ));
        }
        let published = original_at(ledger, stored.sequence)?;
        let state = self
            .state
            .prepare_fact_projection(&data, published, trigger)
            .map_err(fact_state_error)?;
        Ok(Some((data, FactTransaction { state })))
    }

    pub(crate) fn at_position(
        &self,
        ledger: &GlobalLedger,
        position: u64,
    ) -> RuntimeHostResult<Self> {
        if position == 0 || position > ledger.latest_sequence().map_err(fact_transaction_error)? {
            return Err(fact_fatal(
                HostCode::FactLedgerPositionInvalid,
                HostLocation::ProjectFactHistory,
            ));
        }
        let events = history_events(ledger, position).map_err(|_| {
            fact_fatal(
                HostCode::FactHistoryReadFailed,
                HostLocation::ProjectFactHistory,
            )
        })?;
        let mut history = HistoricalFactProjection::at(ledger, &self.state, position, &events)?;
        let active = history
            .active
            .into_iter()
            .map(|(identity, (record, sequence, event_id))| {
                let scope_instances =
                    history.scope_instances.remove(&identity).ok_or_else(|| {
                        fact_fatal(
                            HostCode::FactScopeProjectionMissing,
                            HostLocation::ProjectFactHistory,
                        )
                    })?;
                let publisher = history.publishers.remove(&identity).ok_or_else(|| {
                    fact_fatal(
                        HostCode::FactPublisherProjectionMissing,
                        HostLocation::ProjectFactHistory,
                    )
                })?;
                Ok((
                    identity,
                    StoredFact {
                        content_since_unix_ms: record.observed_at_unix_ms,
                        record,
                        sequence,
                        event_id,
                        scope_instances,
                        publisher,
                    },
                ))
            })
            .collect::<RuntimeHostResult<_>>()?;
        Ok(Self {
            active,
            latest_observed: BTreeMap::new(),
            input_boundaries: history.input_boundaries,
            invalidated: BTreeMap::new(),
            pending: BTreeMap::new(),
            last_sequence: position,
            state: Arc::clone(&self.state),
            capacity_warned: BTreeSet::new(),
        })
    }

    /// #455 P2 (register §1.505, ruling 1): the readings of `catalog`'s pools read from rows of a
    /// list, each computed from its instance's active list fact in this projection
    /// ([`crate::pool_list_rows::pool_list_rows_readings`]); the list enters no projection.
    pub(crate) fn list_pool_readings(
        &self,
        catalog: &actingcommand_policy::CompiledCatalog,
    ) -> actingcommand_policy::GivenPoolReadings {
        crate::pool_list_rows::pool_list_rows_readings(catalog, |instance_id, fact_key| {
            self.active_record(
                &FactScope::Instance {
                    instance_id: instance_id.to_owned(),
                },
                fact_key,
            )
        })
    }

    pub(crate) fn validate_pool_sources(
        &self,
        catalog: &actingcommand_policy::CompiledCatalog,
        mut current_scope_instances: impl FnMut(
            &FactScope,
        ) -> RuntimeHostResult<
            Vec<actingcommand_contract::InstanceId>,
        >,
    ) -> RuntimeHostResult<()> {
        for pool in &catalog.catalog().pools.pools {
            if pool.value_source.is_static() {
                continue;
            }
            let actingcommand_policy::ObservationRef::Fact { fact_key } = &pool.observation else {
                continue;
            };
            for stored in self.active.values().filter(|stored| {
                policy_scope(&stored.record.scope) == pool.scope && stored.record.key == *fact_key
            }) {
                // Workflow #390 POOL-1: a package reading is the pool's base until the next
                // reading or adjustment of its key resets it, so it needs no input invalidation.
                if stored.scope_instances.is_empty()
                    || stored.scope_instances != current_scope_instances(&stored.record.scope)?
                    || !(package_reading(stored)
                        || [EventType::InputCommitted, EventType::InputFailed]
                            .iter()
                            .all(|event| stored.record.invalidate_on.contains(event)))
                {
                    return Err(fact_request(
                        HostCode::PoolFactInvalidationBindingMissing,
                        HostLocation::ProjectFactPools,
                    ));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn validate_input_boundaries(
        &self,
        record: &FactRecord,
        instances: &[actingcommand_contract::InstanceId],
    ) -> RuntimeHostResult<()> {
        self.input_boundaries.check(record, instances)
    }

    fn replay_event(
        &mut self,
        event: &PersistedEvent,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<()> {
        match event.payload() {
            EventPayload::Fact(FactPayload::Published(payload)) => {
                self.replay_publication(event, payload, None, ledger)
            }
            EventPayload::Fact(FactPayload::Invalidated(payload)) => {
                let data = payload.invalidation();
                let entry = self
                    .persisted_tombstone(ledger, &data.scope, &data.key, &data.source_snapshot_id)?
                    .ok_or_else(|| {
                        fact_fatal(
                            SharedCode::FactTombstoneProjectionMissing,
                            HostLocation::ReplayFactEvent,
                        )
                    })?;
                if entry.data != *data || entry.sequence < event.sequence() {
                    return Err(fact_fatal(
                        SharedCode::FactTombstoneProjectionSourceMismatch,
                        HostLocation::ReplayFactEvent,
                    ));
                }
                let identity = (
                    (data.scope.clone(), data.key.clone()),
                    data.source_snapshot_id.clone(),
                );
                if !self.invalidated.contains_key(&identity)
                    && self.active.get(&identity.0).is_none_or(|active| {
                        active.record.source_snapshot_id != data.source_snapshot_id
                    })
                {
                    self.invalidated.insert(
                        identity,
                        InvalidationTombstone {
                            data: data.clone(),
                            sequence: event.sequence(),
                        },
                    );
                    self.trim_recent_tombstones()?;
                    return self.advance(event.sequence(), HostLocation::ReplayFactEvent);
                }
                self.commit_invalidation(payload.invalidation().clone(), event.sequence())
            }
            _ => {
                self.input_boundaries.observe(event)?;
                for invalidation in self.plan_invalidations(event) {
                    self.derive_invalidation(invalidation, event.sequence())?;
                }
                self.advance(event.sequence(), HostLocation::ReplayFactEvent)
            }
        }
    }

    /// A `fact.published` through today's reducer: every record, or only the records whose index
    /// keys are in `named` (Workflow #422 LN-2: a key whose latest record came later is not loaded
    /// from this one).
    fn replay_publication(
        &mut self,
        event: &PersistedEvent,
        payload: &FactPublishedPayload,
        named: Option<&BTreeSet<String>>,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<()> {
        self.input_boundaries
            .check(payload.record(), payload.scope_instances())
            .map_err(|_| {
                fact_fatal(
                    HostCode::FactObservationPrecedesInput,
                    HostLocation::ReplayFactEvent,
                )
            })?;
        let mut complete = self.clone();
        for record in payload.records().filter(|record| {
            named.is_none_or(|keys| {
                keys.contains(&instance_fact_state_key(&record.scope, &record.key))
            })
        }) {
            if complete
                .persisted_tombstone(
                    ledger,
                    &record.scope,
                    &record.key,
                    &record.source_snapshot_id,
                )?
                .is_some_and(|tombstone| tombstone.sequence <= event.sequence())
            {
                return Err(fact_fatal(
                    HostCode::FactSourceSnapshotRepublished,
                    HostLocation::ReplayFactEvent,
                ));
            }
            complete.commit_publish(record.clone(), event.sequence(), *event.event_id())?;
            let stored = complete
                .active
                .get_mut(&(record.scope.clone(), record.key.clone()))
                .ok_or_else(|| {
                    fact_fatal(HostCode::FactCommitMissing, HostLocation::ReplayFactEvent)
                })?;
            stored.scope_instances = payload.scope_instances().to_vec();
            stored.publisher = event.origin().actor();
        }
        *self = complete;
        Ok(())
    }

    /// One record's check as a publication without a reclamation makes it (the store's own tests).
    #[cfg(test)]
    pub(crate) fn preview_publish(
        &self,
        record: &FactRecord,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<Option<EventId>> {
        self.preview_publish_freeing(record, ledger, 0)
    }

    /// One record's check; `freed` is the room of the record's scope a reclamation planned for the
    /// publication frees (Workflow #503 FACT-R), 0 without one.
    fn preview_publish_freeing(
        &self,
        record: &FactRecord,
        ledger: &GlobalLedger,
        freed: usize,
    ) -> RuntimeHostResult<Option<EventId>> {
        record.validate().map_err(|_| {
            fact_request(HostCode::FactRecordInvalid, ContractLocation::PublishFact)
        })?;
        let identity = (record.scope.clone(), record.key.clone());
        if self
            .invalidated
            .contains_key(&(identity.clone(), record.source_snapshot_id.clone()))
            || self
                .persisted_tombstone(
                    ledger,
                    &record.scope,
                    &record.key,
                    &record.source_snapshot_id,
                )?
                .is_some()
        {
            return Err(fact_request(
                HostCode::FactSourceSnapshotInvalidated,
                ContractLocation::PublishFact,
            ));
        }
        let Some(existing) = self.active.get(&identity) else {
            if self
                .latest_observed
                .get(&identity)
                .is_some_and(|latest| record.observed_at_unix_ms <= *latest)
            {
                return Err(fact_request(
                    HostCode::FactObservationNotNewer,
                    ContractLocation::PublishFact,
                ));
            }
            // Workflow #498: a new key counts against its own scope's bound only. Workflow #503
            // FACT-R: less the room a reclamation planned for the publication frees.
            if scope_fact_count(&self.active, &record.scope).saturating_sub(freed)
                >= scope_fact_bound(&record.scope)
            {
                return Err(fact_request(
                    HostCode::FactStoreCapacityExceeded,
                    ContractLocation::PublishFact,
                ));
            }
            return Ok(None);
        };
        if existing.record.source_snapshot_id != record.source_snapshot_id {
            if record.observed_at_unix_ms <= existing.record.observed_at_unix_ms {
                return Err(fact_request(
                    HostCode::FactObservationNotNewer,
                    ContractLocation::PublishFact,
                ));
            }
            return Ok(None);
        }
        if existing.record == *record {
            return Ok(Some(existing.event_id));
        }
        Err(fact_fatal(
            HostCode::FactSourceSnapshotIdentityConflict,
            ContractLocation::PublishFact,
        ))
    }

    pub(crate) fn commit_publish(
        &mut self,
        record: FactRecord,
        sequence: u64,
        event_id: EventId,
    ) -> RuntimeHostResult<()> {
        record
            .validate()
            .map_err(|_| fact_fatal(HostCode::FactRecordInvalid, HostLocation::CommitFact))?;
        if sequence == 0 {
            return Err(fact_fatal(
                HostCode::FactSequenceInvalid,
                HostLocation::CommitFact,
            ));
        }
        let identity = (record.scope.clone(), record.key.clone());
        if self
            .invalidated
            .contains_key(&(identity.clone(), record.source_snapshot_id.clone()))
        {
            return Err(fact_fatal(
                HostCode::FactSourceSnapshotRepublished,
                HostLocation::CommitFact,
            ));
        }
        // Workflow #498: as the history's replay, up to what one snapshot can hold per scope; the
        // preview kept every publication within its scope's bound.
        if !self.active.contains_key(&identity)
            && scope_fact_count(&self.active, &identity.0)
                >= actingcommand_contract::MAX_FACT_RECORDS
        {
            return Err(fact_fatal(
                HostCode::FactStoreCapacityExceeded,
                HostLocation::CommitFact,
            ));
        }
        if let Some(existing) = self.active.get(&identity)
            && existing.record.source_snapshot_id == record.source_snapshot_id
        {
            if existing.record != record || existing.event_id != event_id {
                return Err(fact_fatal(
                    HostCode::FactSourceSnapshotIdentityConflict,
                    HostLocation::CommitFact,
                ));
            }
            return self.advance(sequence, HostLocation::CommitFact);
        }
        let content_since_unix_ms = self
            .active
            .get(&identity)
            .filter(|existing| existing.record.content == record.content)
            .map_or(record.observed_at_unix_ms, |existing| {
                existing.content_since_unix_ms
            });
        self.active.insert(
            identity.clone(),
            StoredFact {
                content_since_unix_ms,
                record,
                sequence,
                event_id,
                scope_instances: Vec::new(),
                // Replay binds the publishing event's actor right after the commit.
                publisher: EventActor::Runtime,
            },
        );
        let observed = self.active[&identity].record.observed_at_unix_ms;
        self.latest_observed
            .entry(identity)
            .and_modify(|latest| *latest = (*latest).max(observed))
            .or_insert(observed);
        self.advance(sequence, HostLocation::CommitFact)
    }

    pub(crate) fn preview_observation(
        &self,
        observation: &actingcommand_contract::FactObservation,
        now: u64,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<Option<EventId>> {
        self.preview_observation_freeing(observation, now, ledger, 0)
    }

    /// Workflow #503 FACT-R: [`Self::preview_observation`] with the room of the observation's
    /// scope that a reclamation planned for its publication frees (`freed`,
    /// [`ExpiryReclamation::freed`]) counted in its two bound checks alone; every other check is
    /// made on the store as it is. With `freed` 0 it is that check.
    pub(crate) fn preview_observation_freeing(
        &self,
        observation: &actingcommand_contract::FactObservation,
        now: u64,
        ledger: &GlobalLedger,
        freed: usize,
    ) -> RuntimeHostResult<Option<EventId>> {
        observation.validate().map_err(|_| {
            fact_request(
                HostCode::FactObservationInvalid,
                ContractLocation::PublishFacts,
            )
        })?;
        let first = &observation.records[0];
        if first.observed_at_unix_ms > now {
            return Err(fact_request(
                HostCode::FactObservationInFuture,
                ContractLocation::PublishFacts,
            ));
        }
        let mut reused = BTreeSet::new();
        let mut new_count = 0;
        let mut new_identities = 0;
        for record in &observation.records {
            match self.preview_publish_freeing(record, ledger, freed)? {
                Some(event) => {
                    reused.insert(event);
                }
                None => new_count += 1,
            }
            if !self
                .active
                .contains_key(&(record.scope.clone(), record.key.clone()))
            {
                new_identities += 1;
            }
        }
        let existing_members = self
            .active
            .values()
            .filter(|stored| {
                stored.record.scope == first.scope
                    && stored.record.source_snapshot_id == first.source_snapshot_id
            })
            .count();
        if new_count > 0
            && observation
                .records
                .iter()
                .filter_map(|record| self.active.get(&(record.scope.clone(), record.key.clone())))
                .any(|replaced| {
                    self.active.values().any(|member| {
                        member.event_id == replaced.event_id
                            && !observation.records.iter().any(|record| {
                                record.scope == member.record.scope
                                    && record.key == member.record.key
                            })
                    })
                })
        {
            return Err(fact_request(
                HostCode::FactObservationIncompleteRefresh,
                ContractLocation::PublishFacts,
            ));
        }
        if reused.len() > 1
            || (!reused.is_empty()
                && (new_count != 0 || existing_members != observation.records.len()))
            || (reused.is_empty() && existing_members != 0)
        {
            return Err(fact_request(
                HostCode::FactObservationVersionConflict,
                ContractLocation::PublishFacts,
            ));
        }
        // Workflow #498: the observation's one scope takes its keys not active yet from its own
        // bound; an invalidated key's identity holds no room (its latest observation time is kept
        // for the rule above). An observation that brings no such key adds nothing and is never
        // compared: a key the scope holds is replaced in place even in a scope a build before
        // 0.12.76 filled past its bound.
        if new_identities > 0
            && scope_fact_count(&self.active, &first.scope).saturating_sub(freed) + new_identities
                > scope_fact_bound(&first.scope)
        {
            return Err(fact_request(
                HostCode::FactStoreCapacityExceeded,
                ContractLocation::PublishFacts,
            ));
        }
        Ok(reused.into_iter().next())
    }

    /// Workflow #503 FACT-R (`contracts/instance-fact-store.md`, "Expiry reclamations"): what a
    /// publication of `observation` at `at_unix_ms` reclaims, when it brings keys its scope does
    /// not hold and they would take the scope past its bound. The candidates are the scope's
    /// records whose expiry lies more than [`actingcommand_contract::FACT_RECLAIM_AFTER_EXPIRY_MS`]
    /// before `at_unix_ms`, but the observation's own keys, a record that lists `runtime.failed`
    /// (the reclamation's warning drops it by the ordinary rule, so it counts as freed),
    /// [`RECLAIM_EXCLUDED_KEYS`] and (fix round 1, review F1) the keys of the scope a condition of
    /// the active catalog reads, which `read_facts` gives ([`CatalogReadFacts`]; called only once
    /// the publication needs room); the longest expired first, then the earlier publication, then
    /// the key; exactly as many as the publication needs. `None` when it needs none, when the
    /// candidates do not cover what it needs (the publication is then refused as before), and when
    /// the warning would drop the record of one of the observation's own keys. Only `read_facts`
    /// fails.
    pub(crate) fn plan_expiry_reclamation(
        &self,
        observation: &actingcommand_contract::FactObservation,
        at_unix_ms: u64,
        read_facts: impl FnOnce() -> RuntimeHostResult<Arc<CatalogReadFacts>>,
    ) -> RuntimeHostResult<Option<ExpiryReclamation>> {
        let Some(first) = observation.records.first() else {
            return Ok(None);
        };
        let scope = &first.scope;
        let keys = observation
            .records
            .iter()
            .map(|record| record.key.as_str())
            .collect::<BTreeSet<_>>();
        let new_identities = observation
            .records
            .iter()
            .filter(|record| {
                !self
                    .active
                    .contains_key(&(record.scope.clone(), record.key.clone()))
            })
            .count();
        if new_identities == 0 {
            return Ok(None);
        }
        let scoped = self
            .active
            .range((scope.clone(), String::new())..)
            .take_while(|((stored, _), _)| stored == scope)
            .map(|(_, fact)| fact)
            .collect::<Vec<_>>();
        let bound = scope_fact_bound(scope);
        let Some(needed) = (scoped.len() + new_identities)
            .checked_sub(bound)
            .filter(|needed| *needed > 0)
        else {
            return Ok(None);
        };
        let listed = scoped
            .iter()
            .filter(|fact| {
                fact.record
                    .invalidate_on
                    .contains(&EventType::RuntimeFailed)
            })
            .collect::<Vec<_>>();
        if listed
            .iter()
            .any(|fact| keys.contains(fact.record.key.as_str()))
        {
            return Ok(None);
        }
        let dropped = listed.len();
        let Some(reclaimed) = needed
            .checked_sub(dropped)
            .filter(|reclaimed| *reclaimed > 0)
        else {
            return Ok(None);
        };
        let read_facts = read_facts()?;
        let read_here = read_facts.keys(scope);
        let mut candidates = scoped
            .into_iter()
            .filter(|fact| {
                fact.record.expires_at_unix_ms.is_some_and(|expires| {
                    expires.saturating_add(actingcommand_contract::FACT_RECLAIM_AFTER_EXPIRY_MS)
                        < at_unix_ms
                }) && !keys.contains(fact.record.key.as_str())
                    && !fact
                        .record
                        .invalidate_on
                        .contains(&EventType::RuntimeFailed)
                    && !RECLAIM_EXCLUDED_KEYS.contains(&fact.record.key.as_str())
                    && !read_here.is_some_and(|read| read.contains(fact.record.key.as_str()))
            })
            .collect::<Vec<_>>();
        if candidates.len() < reclaimed {
            return Ok(None);
        }
        candidates.sort_by(|left, right| {
            left.record
                .expires_at_unix_ms
                .cmp(&right.record.expires_at_unix_ms)
                .then(left.sequence.cmp(&right.sequence))
                .then_with(|| left.record.key.cmp(&right.record.key))
        });
        Ok(Some(ExpiryReclamation {
            scope: scope.clone(),
            bound,
            records: candidates
                .into_iter()
                .take(reclaimed)
                .map(|fact| (fact.record.key.clone(), fact.sequence))
                .collect(),
            dropped,
            read_facts,
        }))
    }

    /// Workflow #503 FACT-R fix round 1 (review F3): `reclamation`, which the publication of
    /// `observation` planned at its own time, planned again at `at_unix_ms`, the time of the warning
    /// drafted for it before anything is written, on this store and with the keys the plan read.
    /// The same plan: every record of it lies more than the margin before the warning, and the
    /// records may be written. Another (the clock stepped back between the two): nothing is
    /// written, and the publication is refused `fact_store_capacity_exceeded`, as one whose
    /// candidates are too few.
    pub(crate) fn confirm_expiry_reclamation(
        &self,
        observation: &actingcommand_contract::FactObservation,
        reclamation: &ExpiryReclamation,
        at_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        let again = self.plan_expiry_reclamation(observation, at_unix_ms, || {
            Ok(Arc::clone(&reclamation.read_facts))
        })?;
        if again.as_ref() == Some(reclamation) {
            return Ok(());
        }
        Err(fact_request(
            HostCode::FactStoreCapacityExceeded,
            ContractLocation::PublishFacts,
        ))
    }

    /// Workflow #503 FACT-R (`contracts/instance-fact-store.md`, "Expiry reclamations"): the
    /// `fact.invalidated` that reclaims `key`'s record in `scope`, published at ledger sequence
    /// `published_sequence`, with its State tombstone: its trigger is the reclamation's warning
    /// `trigger`, its time the record's own expiry. A record whose expiry does not lie more than
    /// the margin before the warning is refused `fact_store_capacity_exceeded`, as the publication
    /// would have been; after [`Self::confirm_expiry_reclamation`] passed at the warning's own
    /// time none is (fix round 1), and the check stays the record's own.
    pub(crate) fn prepare_expiry_reclamation(
        &self,
        ledger: &GlobalLedger,
        scope: &FactScope,
        key: &str,
        published_sequence: u64,
        trigger: &PersistedEvent,
    ) -> RuntimeHostResult<(FactInvalidationEventData, FactTransaction)> {
        let stored = self
            .active
            .get(&(scope.clone(), key.to_owned()))
            .filter(|stored| stored.sequence == published_sequence)
            .ok_or_else(|| {
                fact_fatal(
                    HostCode::FactInvalidationTargetMissing,
                    HostLocation::CommitFactInvalidation,
                )
            })?;
        let expires = stored.record.expires_at_unix_ms.ok_or_else(|| {
            fact_fatal(
                SharedCode::FactInvalidationTargetMismatch,
                HostLocation::CommitFactInvalidation,
            )
        })?;
        if expires.saturating_add(actingcommand_contract::FACT_RECLAIM_AFTER_EXPIRY_MS)
            >= trigger.timestamp_unix_ms()
        {
            return Err(fact_request(
                HostCode::FactStoreCapacityExceeded,
                ContractLocation::PublishFacts,
            ));
        }
        let data = FactInvalidationEventData {
            scope: scope.clone(),
            key: key.to_owned(),
            source_snapshot_id: stored.record.source_snapshot_id.clone(),
            invalidated_at_unix_ms: expires,
            invalidated_by_event_id: *trigger.event_id(),
            invalidated_by_event_type: trigger.event_type(),
        };
        if stored.sequence >= trigger.sequence()
            || !actingcommand_contract::is_expiry_reclamation(&data, &stored.record)
        {
            return Err(fact_fatal(
                SharedCode::FactInvalidationTargetMismatch,
                HostLocation::CommitFactInvalidation,
            ));
        }
        let published = original_at(ledger, stored.sequence)?;
        let state = self
            .state
            .prepare_fact_projection(&data, published, trigger.clone())
            .map_err(fact_state_error)?;
        Ok((data, FactTransaction { state }))
    }

    /// Workflow #503 FACT-R, tests: the State tombstone of any invalidation a test makes up, of the
    /// record the event at `published_sequence` published, triggered by the event at
    /// `trigger_sequence`; the State projection judges it when it is appended.
    #[cfg(test)]
    pub(crate) fn prepare_made_up_invalidation_for_test(
        &self,
        ledger: &GlobalLedger,
        data: &FactInvalidationEventData,
        published_sequence: u64,
        trigger_sequence: u64,
    ) -> RuntimeHostResult<FactTransaction> {
        let published = original_at(ledger, published_sequence)?;
        let trigger = original_at(ledger, trigger_sequence)?;
        let state = self
            .state
            .prepare_fact_projection(data, published, trigger)
            .map_err(fact_state_error)?;
        Ok(FactTransaction { state })
    }

    pub(crate) fn plan_invalidations(
        &self,
        event: &PersistedEvent,
    ) -> Vec<FactInvalidationEventData> {
        if matches!(
            event.event_type(),
            EventType::FactPublished | EventType::FactInvalidated
        ) {
            return Vec::new();
        }
        self.active
            .values()
            .filter(|stored| {
                stored.sequence <= event.sequence()
                    && stored.record.invalidate_on.contains(&event.event_type())
                    && invalidation_scope_matches(event, &stored.scope_instances)
            })
            .map(|stored| FactInvalidationEventData {
                scope: stored.record.scope.clone(),
                key: stored.record.key.clone(),
                source_snapshot_id: stored.record.source_snapshot_id.clone(),
                invalidated_at_unix_ms: event.timestamp_unix_ms(),
                invalidated_by_event_id: *event.event_id(),
                invalidated_by_event_type: event.event_type(),
            })
            .collect()
    }

    pub(crate) fn commit_invalidation(
        &mut self,
        data: FactInvalidationEventData,
        sequence: u64,
    ) -> RuntimeHostResult<()> {
        self.apply_invalidation(data, sequence, true)
    }

    pub(crate) fn acknowledge_generated_invalidation(
        &mut self,
        data: &FactInvalidationEventData,
        sequence: u64,
    ) -> RuntimeHostResult<()> {
        let tombstone_key = (
            (data.scope.clone(), data.key.clone()),
            data.source_snapshot_id.clone(),
        );
        let existing = self.invalidated.get(&tombstone_key).ok_or_else(|| {
            fact_fatal(
                HostCode::FactGeneratedInvalidationMissing,
                HostLocation::AcknowledgeFactInvalidation,
            )
        })?;
        let identity = invalidation_identity(data);
        if existing.data != *data || !self.pending.contains_key(&identity) {
            return Err(fact_fatal(
                HostCode::FactGeneratedInvalidationMismatch,
                HostLocation::AcknowledgeFactInvalidation,
            ));
        }
        let tombstone = self.invalidated.get_mut(&tombstone_key).ok_or_else(|| {
            fact_fatal(
                HostCode::FactGeneratedInvalidationMissing,
                HostLocation::AcknowledgeFactInvalidation,
            )
        })?;
        tombstone.sequence = sequence;
        self.pending.remove(&identity);
        self.trim_recent_tombstones()?;
        Ok(())
    }

    fn derive_invalidation(
        &mut self,
        data: FactInvalidationEventData,
        sequence: u64,
    ) -> RuntimeHostResult<()> {
        let published_sequence = self
            .active
            .get(&(data.scope.clone(), data.key.clone()))
            .ok_or_else(|| {
                fact_fatal(
                    HostCode::FactInvalidationTargetMissing,
                    HostLocation::DeriveFactInvalidation,
                )
            })?
            .sequence;
        self.apply_invalidation(data.clone(), sequence, false)?;
        self.pending.insert(
            invalidation_identity(&data),
            PendingFactInvalidation {
                data,
                published_sequence,
                trigger_sequence: sequence,
            },
        );
        Ok(())
    }

    fn apply_invalidation(
        &mut self,
        data: FactInvalidationEventData,
        sequence: u64,
        persisted: bool,
    ) -> RuntimeHostResult<()> {
        let identity = (data.scope.clone(), data.key.clone());
        let tombstone_key = (identity.clone(), data.source_snapshot_id.clone());
        if let Some(existing) = self.invalidated.get(&tombstone_key) {
            if existing.data != data {
                return Err(fact_fatal(
                    SharedCode::FactInvalidationIdentityConflict,
                    HostLocation::CommitFactInvalidation,
                ));
            }
            if persisted {
                self.pending.remove(&invalidation_identity(&data));
                let tombstone = self.invalidated.get_mut(&tombstone_key).ok_or_else(|| {
                    fact_fatal(
                        HostCode::FactInvalidationTargetMissing,
                        HostLocation::CommitFactInvalidation,
                    )
                })?;
                tombstone.sequence = sequence;
                self.trim_recent_tombstones()?;
            }
            return self.advance(sequence, HostLocation::CommitFactInvalidation);
        }
        let active = self.active.get(&identity).ok_or_else(|| {
            fact_fatal(
                HostCode::FactInvalidationTargetMissing,
                HostLocation::CommitFactInvalidation,
            )
        })?;
        if active.record.source_snapshot_id != data.source_snapshot_id
            || !(active
                .record
                .invalidate_on
                .contains(&data.invalidated_by_event_type)
                || actingcommand_contract::is_adjustment_invalidation(&data)
                || actingcommand_contract::is_expiry_reclamation(&data, &active.record))
        {
            return Err(fact_fatal(
                SharedCode::FactInvalidationTargetMismatch,
                HostLocation::CommitFactInvalidation,
            ));
        }
        self.active.remove(&identity);
        self.invalidated.insert(
            tombstone_key,
            InvalidationTombstone {
                data: data.clone(),
                sequence,
            },
        );
        self.latest_observed
            .entry(identity.clone())
            .and_modify(|at| *at = (*at).max(data.invalidated_at_unix_ms))
            .or_insert(data.invalidated_at_unix_ms);
        if persisted {
            self.trim_recent_tombstones()?;
        }
        self.advance(sequence, HostLocation::CommitFactInvalidation)
    }

    fn persisted_tombstone(
        &self,
        ledger: &GlobalLedger,
        scope: &FactScope,
        key: &str,
        source_snapshot_id: &str,
    ) -> RuntimeHostResult<Option<InvalidationTombstone>> {
        persisted_tombstone(&self.state, ledger, scope, key, source_snapshot_id)
    }

    /// Keeps at most `MAX_RECENT_FACT_TOMBSTONES` tombstones of each scope in memory, dropping a
    /// scope's oldest written one first (Workflow #498: per scope, as the active facts are
    /// bounded; the State document's tombstone still refuses a dropped one's snapshot).
    fn trim_recent_tombstones(&mut self) -> RuntimeHostResult<()> {
        let mut counts = BTreeMap::<FactScope, usize>::new();
        for (identity, _) in self.invalidated.keys() {
            *counts.entry(identity.0.clone()).or_default() += 1;
        }
        for (scope, count) in counts {
            for _ in MAX_RECENT_FACT_TOMBSTONES..count {
                let candidate = self
                    .invalidated
                    .iter()
                    .filter(|((identity, _), tombstone)| {
                        identity.0 == scope
                            && !self
                                .pending
                                .contains_key(&invalidation_identity(&tombstone.data))
                    })
                    .min_by_key(|(identity, tombstone)| (tombstone.sequence, *identity))
                    .map(|(identity, _)| identity.clone())
                    .ok_or_else(|| {
                        fact_fatal(
                            HostCode::FactTombstoneCompactionBlocked,
                            HostLocation::CompactFactTombstones,
                        )
                    })?;
                self.invalidated.remove(&candidate);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn apply_trigger(&mut self, event_type: EventType, event_id: EventId, at: u64) {
        let invalidations = self
            .active
            .values()
            .filter(|stored| stored.record.invalidate_on.contains(&event_type))
            .map(|stored| FactInvalidationEventData {
                scope: stored.record.scope.clone(),
                key: stored.record.key.clone(),
                source_snapshot_id: stored.record.source_snapshot_id.clone(),
                invalidated_at_unix_ms: at,
                invalidated_by_event_id: event_id,
                invalidated_by_event_type: event_type,
            })
            .collect::<Vec<_>>();
        for data in invalidations {
            self.derive_invalidation(data, self.last_sequence + 1)
                .expect("test trigger invalidation");
        }
    }

    fn advance(&mut self, sequence: u64, operation: impl Into<Location>) -> RuntimeHostResult<()> {
        let operation: Location = operation.into();
        if sequence == 0 || sequence < self.last_sequence {
            return Err(fact_fatal(HostCode::FactSequenceInvalid, operation));
        }
        self.last_sequence = sequence;
        Ok(())
    }

    /// The active record stored under exactly this scope and key, if any.
    pub(crate) fn active_record(&self, scope: &FactScope, key: &str) -> Option<&FactRecord> {
        self.active
            .get(&(scope.clone(), key.to_owned()))
            .map(|stored| &stored.record)
    }

    /// Workflow #522 BOOK-B4b-2: [`Self::active_record`], with since when the key has held what that
    /// record holds ([`StoredFact::content_since_unix_ms`]): a record that reads the same again does
    /// not move it.
    pub(crate) fn active_record_since(
        &self,
        scope: &FactScope,
        key: &str,
    ) -> Option<(&FactRecord, u64)> {
        self.active
            .get(&(scope.clone(), key.to_owned()))
            .map(|stored| (&stored.record, stored.content_since_unix_ms))
    }

    /// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 6): whether the active
    /// record under exactly this scope and key is a real reading: one the Runtime published from a
    /// reading mark (`resource_reading:`), a package's or a recognition maintenance package's;
    /// never an adjustment's write nor a client's publication.
    pub(crate) fn active_is_reading(&self, scope: &FactScope, key: &str) -> bool {
        self.active
            .get(&(scope.clone(), key.to_owned()))
            .is_some_and(|stored| {
                stored.publisher == EventActor::Runtime
                    && stored
                        .record
                        .source_detector
                        .starts_with(actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX)
            })
    }

    /// Workflow #522 BOOK-B4a-3: the active records the Runtime published under exactly the instance
    /// scope of `alias` from a reading mark or an adjustment of one ([`package_reading`]), the only
    /// ones a run's end books on, in key order, each with whether it is a real reading
    /// ([`Self::active_is_reading`]).
    pub(crate) fn own_package_readings(&self, alias: &str) -> Vec<(&FactRecord, bool)> {
        self.active
            .values()
            .filter(|stored| {
                matches!(&stored.record.scope, FactScope::Instance { instance_id }
                    if instance_id == alias)
                    && package_reading(stored)
            })
            .map(|stored| {
                let reading = stored
                    .record
                    .source_detector
                    .starts_with(actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX);
                (&stored.record, reading)
            })
            .collect()
    }

    /// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 7): every instance alias
    /// whose own active record of `key` the store holds, whatever instance is registered.
    pub(crate) fn instances_holding(&self, key: &str) -> BTreeSet<String> {
        self.active
            .values()
            .map(|stored| &stored.record)
            .filter(|record| record.key == key)
            .filter_map(|record| match &record.scope {
                FactScope::Instance { instance_id } => Some(instance_id.clone()),
                FactScope::Server { .. } | FactScope::Game { .. } => None,
            })
            .collect()
    }

    /// #503 ISO-A: the latest observation the store keeps for exactly this scope and key, its
    /// record active or not (an invalidated key keeps its invalidation's), which a new record of
    /// the key must be newer than while none is active (`preview_publish`); `None` for a key never
    /// observed.
    pub(crate) fn latest_observed_unix_ms(&self, scope: &FactScope, key: &str) -> Option<u64> {
        self.latest_observed
            .get(&(scope.clone(), key.to_owned()))
            .copied()
    }

    /// The active record under exactly this scope and key with the sequence and id of the
    /// `fact.published` event that carried it (Workflow #308 RT-S1a).
    pub(crate) fn active_revision(
        &self,
        scope: &FactScope,
        key: &str,
    ) -> Option<(&FactRecord, u64, EventId)> {
        self.active
            .get(&(scope.clone(), key.to_owned()))
            .map(|stored| (&stored.record, stored.sequence, stored.event_id))
    }

    /// The active record for `key` that applies to `context`, the most specific scope first
    /// (instance over server over game); `None` when no active record applies.
    pub(crate) fn resolve_active(
        &self,
        context: &InstanceFactContext,
        key: &str,
    ) -> Option<&FactRecord> {
        self.active
            .values()
            .map(|stored| &stored.record)
            .filter(|record| record.key == key && record.scope.matches(context))
            .max_by_key(|record| scope_specificity(&record.scope))
    }

    /// The active records that apply to one instance (Workflow #389 MCP-4): its own, and those
    /// of its server and game when `shared` names them (server, game); ordered as `snapshot`
    /// orders them, by key, then by scope (`fact_view_order`). Workflow #503 FACT-P fix round 1:
    /// borrowed, so that a reader keeps what it answers before it clones anything.
    pub(crate) fn instance_records(
        &self,
        instance_alias: &str,
        shared: Option<(&str, &str)>,
    ) -> Vec<&FactRecord> {
        let mut records = self
            .active
            .values()
            .map(|stored| &stored.record)
            .filter(|record| match &record.scope {
                FactScope::Instance { instance_id } => instance_id == instance_alias,
                FactScope::Server { server_id } => {
                    shared.is_some_and(|(server, _)| server == server_id)
                }
                FactScope::Game { game_id } => shared.is_some_and(|(_, game)| game == game_id),
            })
            .collect::<Vec<_>>();
        records.sort_by(|left, right| view_order(left, right));
        records
    }

    pub(crate) fn snapshot(
        &self,
        context: InstanceFactContext,
        ledger_position: u64,
    ) -> RuntimeHostResult<InstanceFactSnapshot> {
        context.validate().map_err(|_| {
            fact_request(HostCode::FactContextInvalid, HostLocation::ReadFactSnapshot)
        })?;
        if ledger_position == 0 {
            return Err(fact_fatal(
                HostCode::FactLedgerPositionInvalid,
                HostLocation::ReadFactSnapshot,
            ));
        }
        let mut records = self
            .active
            .values()
            .filter(|stored| stored.record.scope.matches(&context))
            .map(|stored| stored.record.clone())
            .collect::<Vec<_>>();
        records.sort_by(view_order);
        let snapshot_id = snapshot_id(&context, ledger_position, &records)?;
        let snapshot = InstanceFactSnapshot {
            snapshot_id,
            ledger_position,
            context,
            records,
        };
        snapshot.validate().map_err(|_| {
            fact_fatal(
                HostCode::FactSnapshotInvalid,
                HostLocation::ReadFactSnapshot,
            )
        })?;
        Ok(snapshot)
    }

    pub(crate) fn overlay_policy_facts(
        &self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        ledger_position: u64,
    ) -> RuntimeHostResult<EvaluationFacts> {
        self.overlay_policy_facts_with_left_out(facts, resources, ledger_position)
            .map(|(facts, _)| facts)
    }

    /// `overlay_policy_facts` with the record lists the projection left out for their rows
    /// (Workflow #428 S168-LB1a, `contracts/instance-fact-store.md`, "Left out of the projection").
    pub(crate) fn overlay_policy_facts_with_left_out(
        &self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        ledger_position: u64,
    ) -> RuntimeHostResult<(EvaluationFacts, LeftOutRecordLists)> {
        self.overlay_policy_facts_with_disposition(
            facts,
            resources,
            ledger_position,
            PolicyFactConflictDisposition::FatalInvariant,
            HostLocation::ProjectPolicyFacts,
        )
    }

    pub(crate) fn overlay_external_policy_facts(
        &self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        ledger_position: u64,
    ) -> RuntimeHostResult<EvaluationFacts> {
        self.overlay_policy_facts_with_disposition(
            facts,
            resources,
            ledger_position,
            PolicyFactConflictDisposition::RejectCaller,
            ContractLocation::ProjectPolicyForward,
        )
        .map(|(facts, _)| facts)
    }

    fn overlay_policy_facts_with_disposition(
        &self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        ledger_position: u64,
        conflict_disposition: PolicyFactConflictDisposition,
        operation: impl Into<Location>,
    ) -> RuntimeHostResult<(EvaluationFacts, LeftOutRecordLists)> {
        let operation: Location = operation.into();
        // Workflow #308 RT-S1a: a resource target policy is written only by its formal entry
        // into the store; neither the configuration nor a forward caller may supply one.
        if facts
            .facts
            .iter()
            .any(|fact| fact.fact_key == RESOURCE_TARGETS_FACT_KEY)
        {
            return Err(RuntimeHostError::request(
                HostCode::ResourceTargetsKeyReserved,
                operation,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        // Workflow #455 RR2: so is an instance's goal records record, written only by the goal
        // edit (`EditGoal`).
        if facts
            .facts
            .iter()
            .any(|fact| fact.fact_key == GOAL_RECORDS_FACT_KEY)
        {
            return Err(RuntimeHostError::request(
                HostCode::GoalRecordsKeyReserved,
                operation,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        let mut projected = facts.clone();
        let contexts = projected
            .instances
            .iter()
            .map(instance_context)
            .collect::<Vec<_>>();
        let mut seen = projected
            .facts
            .iter()
            .map(|fact| policy_fact_identity(&fact.scope, &fact.fact_key))
            .collect::<BTreeSet<_>>();
        let mut selected = BTreeMap::<FactIdentity, &StoredFact>::new();
        let mut left_out = LeftOutRecordLists::new();
        for stored in self.active.values() {
            // The instance projection consumes the policy instance keys, the priority
            // offset projection the offset keys and the expected-duration projection (SCH-M
            // ED-2) the run-duration samples; none of them is an ordinary fact. Workflow #428
            // S168-LB1a: a list reading is a selection's input, never the scheduler's. Workflow
            // #522 BOOK-B1: an instance's resource book is no fact of an evaluation either, so
            // every reader sees the same facts with it and without it.
            if is_policy_instance_fact_key(&stored.record.key)
                || priority_offset_task_id(&stored.record.key).is_some()
                || stored.record.key == crate::run_duration::RUN_DURATION_FACT_KEY
                || stored.record.key == actingcommand_contract::RESOURCE_BOOK_FACT_KEY
                || stored.record.key == crate::display_calibration::KEY
                || actingcommand_contract::is_list_reading_key(&stored.record.key)
            {
                continue;
            }
            let applies = contexts
                .iter()
                .filter(|context| stored.record.scope.matches(context))
                .map(|context| context.instance_id.as_str())
                .collect::<Vec<_>>();
            if applies.is_empty() {
                continue;
            }
            // Workflow #428 S168-LB1a (#419): a record list of more rows than the evaluation
            // reads is left out for every instance its scope applies to, so the evaluation never
            // refuses its whole input for one long list.
            if let FactContent::Inline {
                value: ContractFactValue::RecordList(rows),
            } = &stored.record.content
                && rows.len() > actingcommand_policy::MAX_OBSERVED_RECORD_LIST_ROWS
            {
                left_out.push(LeftOutRecordList {
                    scope: stored.record.scope.clone(),
                    fact_key: stored.record.key.clone(),
                    rows: rows.len(),
                    event_id: stored.event_id,
                    instances: applies.into_iter().map(str::to_owned).collect(),
                });
                continue;
            }
            selected.insert(
                (stored.record.scope.clone(), stored.record.key.clone()),
                stored,
            );
        }
        for (identity, stored) in &selected {
            let scope = policy_scope(&identity.0);
            let fact_key = identity.1.clone();
            if !seen.insert(policy_fact_identity(&scope, &fact_key)) {
                return Err(match conflict_disposition {
                    PolicyFactConflictDisposition::FatalInvariant => {
                        fact_fatal(HostCode::PolicyFactAuthorityConflict, operation)
                    }
                    PolicyFactConflictDisposition::RejectCaller => RuntimeHostError::request(
                        HostCode::PolicyFactAuthorityConflict,
                        operation,
                        RuntimeErrorCode::InvalidRequest,
                    ),
                });
            }
            let FactContent::Inline { value } = &stored.record.content else {
                continue;
            };
            projected.facts.push(ObservedFact {
                scope,
                fact_key,
                value: policy_value(value),
                observed_at_unix_ms: stored.record.observed_at_unix_ms,
                expires_at_unix_ms: stored.record.expires_at_unix_ms,
                confidence_milli: stored.record.confidence_milli,
            });
        }
        projected.facts.sort_by(|left, right| {
            policy_scope_key(&left.scope)
                .cmp(&policy_scope_key(&right.scope))
                .then_with(|| left.fact_key.cmp(&right.fact_key))
        });
        projected.outcomes.sort_by(|left, right| {
            (&left.instance_id, &left.task_id, &left.outcome_key).cmp(&(
                &right.instance_id,
                &right.task_id,
                &right.outcome_key,
            ))
        });
        projected.tasks.sort_by(|left, right| {
            (&left.instance_id, &left.task_id).cmp(&(&right.instance_id, &right.task_id))
        });
        projected.instances.iter_mut().for_each(|instance| {
            instance.capability_operation_ids.sort();
            instance.preferred_task_ids.sort();
        });
        projected
            .instances
            .sort_by(|left, right| left.instance_id.cmp(&right.instance_id));
        let authority_revisions = selected
            .iter()
            .map(|((scope, key), stored)| {
                (
                    scope,
                    key,
                    &stored.record.source_snapshot_id,
                    stored.sequence,
                    stored.event_id,
                )
            })
            .collect::<Vec<_>>();
        // The authoritative projection identifies the priority offsets it consumed by their
        // (scope, task, offset, observation time); an external projection consumes none.
        let offset_identity: Vec<PriorityOffsetIdentity> = match conflict_disposition {
            PolicyFactConflictDisposition::FatalInvariant => self
                .active_priority_offsets(&contexts, operation)?
                .into_iter()
                .map(|offset| {
                    (
                        offset.scope,
                        offset.task_id,
                        offset.offset_milli,
                        offset.observed_at_unix_ms,
                    )
                })
                .collect(),
            PolicyFactConflictDisposition::RejectCaller => Vec::new(),
        };
        projected.ledger_position = ledger_position;
        projected.fact_snapshot_id = combined_policy_snapshot_id(
            &projected,
            resources,
            &authority_revisions,
            &offset_identity,
        )?;
        Ok((projected, left_out))
    }

    /// Every active priority offset record whose scope applies to at least one of
    /// `contexts`, in store order (scope, then key). A record whose task identifier or value
    /// breaks the publish rules is refused as `priority_offset_invalid`, never skipped.
    pub(crate) fn active_priority_offsets(
        &self,
        contexts: &[InstanceFactContext],
        operation: impl Into<Location>,
    ) -> RuntimeHostResult<Vec<ActivePriorityOffset>> {
        let operation: Location = operation.into();
        let mut offsets = Vec::new();
        for stored in self.active.values() {
            let Some(task_id) = priority_offset_task_id(&stored.record.key) else {
                continue;
            };
            if !contexts
                .iter()
                .any(|context| stored.record.scope.matches(context))
            {
                continue;
            }
            let offset_milli = priority_offset_milli(&stored.record)
                .filter(|_| valid_priority_offset_task_id(task_id))
                .ok_or_else(|| {
                    RuntimeHostError::request(
                        SharedCode::PriorityOffsetInvalid,
                        operation,
                        RuntimeErrorCode::InvalidRequest,
                    )
                })?;
            offsets.push(ActivePriorityOffset {
                scope: stored.record.scope.clone(),
                task_id: task_id.to_owned(),
                offset_milli,
                origin: priority_offset_origin(stored.publisher),
                observed_at_unix_ms: stored.record.observed_at_unix_ms,
                expires_at_unix_ms: stored.record.expires_at_unix_ms,
            });
        }
        Ok(offsets)
    }

    /// The active records (#407 PERF-READ: the performance status's `facts.instance_facts`).
    pub(crate) fn active_count(&self) -> usize {
        self.active.len()
    }

    /// Workflow #498 FACT-CAP (`contracts/instance-fact-store.md`, "Capacity ledger"): each
    /// instance (its alias) whose own active facts reached `FACT_CAPACITY_WARNING_FACTS` since the
    /// last call, with their count, once per episode; an instance whose count fell back under it
    /// ends its episode, so its next rise is reported again. The episodes are kept in memory: a
    /// start begins none, and an instance at or past the share at a start is reported once more.
    pub(crate) fn capacity_warnings_due(&mut self) -> Vec<(String, usize)> {
        let mut counts = BTreeMap::<&str, usize>::new();
        for (scope, _) in self.active.keys() {
            if let FactScope::Instance { instance_id } = scope {
                *counts.entry(instance_id.as_str()).or_default() += 1;
            }
        }
        self.capacity_warned.retain(|alias| {
            counts
                .get(alias.as_str())
                .is_some_and(|count| *count >= FACT_CAPACITY_WARNING_FACTS)
        });
        let mut due = Vec::new();
        for (alias, count) in counts {
            if count >= FACT_CAPACITY_WARNING_FACTS && self.capacity_warned.insert(alias.to_owned())
            {
                due.push((alias.to_owned(), count));
            }
        }
        due
    }
}

/// Builds the evaluation's manual priority offsets from active offset records (Workflow #308
/// slice 4a-2). An instance-scoped record is the entry of that instance. A task's single
/// server- or game-scoped record that applies to every evaluated instance is the task-level
/// entry (`instance_id: None`), which the evaluator applies to every instance without an
/// instance-level entry of its own. When a task's server/game records apply to only some of
/// the evaluated instances, or more than one of them applies, no single task-level entry can
/// express them: every instance then gets its own entry from its most specific record
/// (instance over server over game), the store's own resolution order.
pub(crate) fn resolve_priority_offsets(
    offsets: &[ActivePriorityOffset],
    instances: &[InstanceSnapshot],
) -> Vec<actingcommand_policy::PriorityOffset> {
    let contexts = instances.iter().map(instance_context).collect::<Vec<_>>();
    let mut by_task = BTreeMap::<&str, Vec<&ActivePriorityOffset>>::new();
    for offset in offsets {
        by_task
            .entry(offset.task_id.as_str())
            .or_default()
            .push(offset);
    }
    let entry = |offset: &ActivePriorityOffset, instance_id: Option<String>| {
        actingcommand_policy::PriorityOffset {
            task_id: offset.task_id.clone(),
            instance_id,
            offset_milli: offset.offset_milli,
            origin: offset.origin,
            observed_at_unix_ms: offset.observed_at_unix_ms,
        }
    };
    let mut resolved = Vec::new();
    for records in by_task.values() {
        let shared = records
            .iter()
            .filter(|offset| !matches!(offset.scope, FactScope::Instance { .. }))
            .collect::<Vec<_>>();
        match shared.as_slice() {
            [] => {}
            [only] if contexts.iter().all(|context| only.scope.matches(context)) => {
                resolved.push(entry(only, None));
            }
            _ => {
                for context in &contexts {
                    if let Some(most_specific) = records
                        .iter()
                        .filter(|offset| offset.scope.matches(context))
                        .max_by_key(|offset| scope_specificity(&offset.scope))
                    {
                        resolved.push(entry(most_specific, Some(context.instance_id.clone())));
                    }
                }
                continue;
            }
        }
        for offset in records {
            if let FactScope::Instance { instance_id } = &offset.scope {
                resolved.push(entry(offset, Some(instance_id.clone())));
            }
        }
    }
    resolved
}

/// Workflow #422 LN-2: for each tagged publication in `events`, the first event after it through
/// `through` that replay would have invalidated its records on: an event of a type in the
/// records' `invalidate_on` (the records of one publication share it and its scope instances)
/// whose scope matches (`invalidation_scope_matches`). A fact's own events are never triggers.
/// An input type is read only when a scope instance's boundary of that type lies after the
/// publication, by the type and those instances; any other type is read by its type index.
fn first_triggers(
    ledger: &GlobalLedger,
    events: &BTreeMap<u64, LoadedEvent>,
    through: u64,
) -> RuntimeHostResult<Vec<PersistedEvent>> {
    let mut boundaries = BTreeMap::<(actingcommand_contract::InstanceId, bool), u64>::new();
    for (sequence, (event, _)) in events {
        let failed = match event.event_type() {
            EventType::InputCommitted => false,
            EventType::InputFailed => true,
            _ => continue,
        };
        if let Some(instance) = event.links().instance_id() {
            boundaries.insert((*instance, failed), *sequence);
        }
    }
    let mut triggers = BTreeMap::<u64, PersistedEvent>::new();
    for (published, (event, named)) in events {
        let (EventPayload::Fact(FactPayload::Published(payload)), Some(_)) =
            (event.payload(), named)
        else {
            continue;
        };
        let instances = payload.scope_instances();
        let mut first: Option<PersistedEvent> = None;
        for trigger_type in &payload.record().invalidate_on {
            let found = match trigger_type {
                EventType::FactPublished | EventType::FactInvalidated => None,
                EventType::InputCommitted | EventType::InputFailed => {
                    let failed = *trigger_type == EventType::InputFailed;
                    let after_publication = instances.iter().any(|instance| {
                        boundaries
                            .get(&(*instance, failed))
                            .is_some_and(|boundary| boundary > published)
                    });
                    if after_publication {
                        ledger
                            .query_page(
                                EventQuery {
                                    event_type: Some(*trigger_type),
                                    instance_ids: instances.to_vec(),
                                    ..EventQuery::default()
                                },
                                *published,
                                through,
                                1,
                            )
                            .map_err(trigger_read_error)?
                            .into_iter()
                            .find(|candidate| invalidation_scope_matches(candidate, instances))
                    } else {
                        None
                    }
                }
                _ => {
                    let mut pages = LedgerPages::new(
                        ledger,
                        EventQuery {
                            event_type: Some(*trigger_type),
                            ..EventQuery::default()
                        },
                        *published,
                        through,
                        ledger.history_page_events(),
                    );
                    let mut found = None;
                    while found.is_none() {
                        let Some(page) = pages.next_page().map_err(trigger_read_error)? else {
                            break;
                        };
                        found = page
                            .into_iter()
                            .find(|candidate| invalidation_scope_matches(candidate, instances));
                    }
                    found
                }
            };
            if let Some(found) = found
                && first
                    .as_ref()
                    .is_none_or(|first| found.sequence() < first.sequence())
            {
                first = Some(found);
            }
        }
        if let Some(first) = first {
            triggers.insert(first.sequence(), first);
        }
    }
    Ok(triggers.into_values().collect())
}

/// The tagged state's read failed. A row that disagrees with its record is relayed as the
/// ledger's fatal `ledger_tag_index_mismatch` with the ledger's values; any other failure stops
/// the start as `fact_store_recovery_failed` with the ledger's failure as its detail.
fn tagged_state_error(error: actingcommand_ledger::GlobalLedgerError) -> RuntimeHostError {
    if error.code() != LedgerCode::LedgerTagIndexMismatch.as_str() {
        return trigger_read_error(error);
    }
    let relayed = RuntimeHostError::relayed_fatal(
        error.code(),
        error.operation(),
        RuntimeErrorCode::LedgerFailure,
    )
    .with_native_detail(format!("{error}; detail={:?}", error.detail()));
    match error.outcome_values() {
        Some(values) => {
            let values = values.clone();
            relayed.with_outcome_values(|_| values)
        }
        None => relayed,
    }
}

fn trigger_read_error(error: actingcommand_ledger::GlobalLedgerError) -> RuntimeHostError {
    fact_fatal(
        HostCode::FactStoreRecoveryFailed,
        HostLocation::RecoverFactStore,
    )
    .with_native_detail(format!("{error}; detail={:?}", error.detail()))
}

/// Workflow #422 LN-2, tests: [`InstanceFactStore::view_for_test`].
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FactStoreView {
    pub(crate) active: Vec<ActiveFactView>,
    pub(crate) latest_observed: BTreeMap<(FactScope, String), u64>,
    pub(crate) input_boundaries: BTreeMap<actingcommand_contract::InstanceId, [u64; 2]>,
    /// The latest tombstone of each key without an active record, with its sequence.
    pub(crate) tombstones: BTreeMap<(FactScope, String), (FactInvalidationEventData, u64)>,
    /// Each pending invalidation with its publication's and its trigger's sequences.
    pub(crate) pending: Vec<(FactInvalidationEventData, u64, u64)>,
    pub(crate) last_sequence: u64,
}

/// Workflow #422 LN-2, tests: one active record with its publication's sequence, event id,
/// scope instances and publisher.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActiveFactView {
    pub(crate) record: FactRecord,
    pub(crate) sequence: u64,
    pub(crate) event_id: EventId,
    pub(crate) scope_instances: Vec<actingcommand_contract::InstanceId>,
    pub(crate) publisher: EventActor,
}

fn invalidation_identity(data: &FactInvalidationEventData) -> InvalidationIdentity {
    (
        data.scope.clone(),
        data.key.clone(),
        data.source_snapshot_id.clone(),
        data.invalidated_by_event_id,
    )
}

fn instance_context(instance: &InstanceSnapshot) -> InstanceFactContext {
    InstanceFactContext {
        instance_id: instance.instance_id.clone(),
        server_id: instance.server_id.clone(),
        game_id: instance.game_id.clone(),
    }
}

pub(crate) fn policy_scope(scope: &FactScope) -> ScopeSelector {
    match scope {
        FactScope::Instance { instance_id } => ScopeSelector::Instance {
            instance_id: instance_id.clone(),
        },
        FactScope::Server { server_id } => ScopeSelector::Server {
            server_id: server_id.clone(),
        },
        FactScope::Game { game_id } => ScopeSelector::Game {
            game_id: game_id.clone(),
        },
    }
}

fn policy_fact_identity(scope: &ScopeSelector, fact_key: &str) -> String {
    format!("{}\u{1f}{fact_key}", policy_scope_key(scope))
}

/// A stored value as the evaluation reads it (Workflow #429 R-8: the pack schedule's rows are
/// read in this one form, from the evaluation's facts and from the store alike).
pub(crate) fn policy_value(value: &ContractFactValue) -> PolicyFactValue {
    match value {
        ContractFactValue::Boolean(value) => PolicyFactValue::Boolean(*value),
        ContractFactValue::Integer(value) => PolicyFactValue::Integer(*value),
        ContractFactValue::String(value) => PolicyFactValue::String(value.clone()),
        ContractFactValue::TimestampMs(value) => PolicyFactValue::TimestampMs(*value),
        ContractFactValue::DurationMs(value) => PolicyFactValue::DurationMs(*value),
        ContractFactValue::RecordList(records) => PolicyFactValue::RecordList(
            records
                .iter()
                .map(|record| {
                    record
                        .iter()
                        .map(|(key, value)| (key.clone(), policy_scalar(value)))
                        .collect()
                })
                .collect(),
        ),
    }
}

fn policy_scalar(value: &ContractFactScalar) -> PolicyFactScalar {
    match value {
        ContractFactScalar::Boolean(value) => PolicyFactScalar::Boolean(*value),
        ContractFactScalar::Integer(value) => PolicyFactScalar::Integer(*value),
        ContractFactScalar::String(value) => PolicyFactScalar::String(value.clone()),
        ContractFactScalar::TimestampMs(value) => PolicyFactScalar::TimestampMs(*value),
        ContractFactScalar::DurationMs(value) => PolicyFactScalar::DurationMs(*value),
    }
}

fn policy_scope_key(scope: &ScopeSelector) -> String {
    match scope {
        ScopeSelector::Instance { instance_id } => format!("instance:{instance_id}"),
        ScopeSelector::Server { server_id } => format!("server:{server_id}"),
        ScopeSelector::Game { game_id } => format!("game:{game_id}"),
    }
}

fn snapshot_id(
    context: &InstanceFactContext,
    ledger_position: u64,
    records: &[FactRecord],
) -> RuntimeHostResult<String> {
    let bytes = serde_json::to_vec(&(context, ledger_position, records)).map_err(|_| {
        fact_fatal(
            HostCode::FactSnapshotEncodeFailed,
            HostLocation::HashFactSnapshot,
        )
    })?;
    Ok(format!("snapshot:fact:{:x}", Sha256::digest(bytes)))
}

/// The consumed priority offsets' identity: (scope, task, offset in milli, observed at).
type PriorityOffsetIdentity = (FactScope, String, i32, u64);

fn combined_policy_snapshot_id<T: serde::Serialize>(
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    authority_revisions: &[T],
    offset_identity: &[PriorityOffsetIdentity],
) -> RuntimeHostResult<String> {
    let mut resources = resources.clone();
    resources
        .pools
        .sort_by(|left, right| left.pool_id.cmp(&right.pool_id));
    resources
        .hosts
        .sort_by(|left, right| left.host_id.cmp(&right.host_id));
    // Without offsets the hashed tuple is exactly the one before offsets existed, so an
    // unchanged configuration keeps its snapshot identity.
    let bytes = if offset_identity.is_empty() {
        serde_json::to_vec(&(
            &facts.facts,
            &facts.outcomes,
            &facts.tasks,
            &facts.instances,
            &resources,
            authority_revisions,
        ))
    } else {
        serde_json::to_vec(&(
            &facts.facts,
            &facts.outcomes,
            &facts.tasks,
            &facts.instances,
            &resources,
            authority_revisions,
            offset_identity,
        ))
    }
    .map_err(|_| {
        fact_fatal(
            HostCode::FactSnapshotEncodeFailed,
            HostLocation::HashPolicyFactSnapshot,
        )
    })?;
    Ok(format!("snapshot:policy-fact:{:x}", Sha256::digest(bytes)))
}

/// Workflow #522 BOOK-B4a-3: the identity of the inputs `snapshot_id` names with the resource books
/// an evaluation of them is given, `books` the identity of each instance's by its alias. Asked only
/// when a book is given: without one the inputs keep the identity they have.
pub(crate) fn snapshot_id_with_books(
    snapshot_id: &str,
    books: &BTreeMap<String, String>,
) -> RuntimeHostResult<String> {
    let bytes = serde_json::to_vec(&(snapshot_id, books)).map_err(|_| {
        fact_fatal(
            HostCode::FactSnapshotEncodeFailed,
            HostLocation::HashPolicyFactSnapshot,
        )
    })?;
    Ok(format!("snapshot:policy-fact:{:x}", Sha256::digest(bytes)))
}

fn fact_request(code: impl Into<Code>, operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::request(code, operation, RuntimeErrorCode::InvalidRequest)
}

fn fact_fatal(code: impl Into<Code>, operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(code, operation, RuntimeErrorCode::RuntimeHalted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::{FactTtlPolicy, FactTtlSource};
    use actingcommand_policy::{
        HostResourceSnapshot, ObservedOutcome, PoolValueSnapshot, TaskRuntimeSnapshot,
    };
    use tempfile::TempDir;

    fn store_with_state(state: Arc<RuntimeStateStore>) -> InstanceFactStore {
        InstanceFactStore {
            active: BTreeMap::new(),
            latest_observed: BTreeMap::new(),
            input_boundaries: InputInvalidationBoundaries::default(),
            invalidated: BTreeMap::new(),
            pending: BTreeMap::new(),
            last_sequence: 0,
            state,
            capacity_warned: BTreeSet::new(),
        }
    }

    fn empty_store() -> (TempDir, InstanceFactStore) {
        let root = TempDir::new().expect("tempdir");
        let state = Arc::new(
            RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("state store"),
        );
        (root, store_with_state(state))
    }

    fn resources() -> EvaluationResources {
        EvaluationResources {
            pools: vec![PoolValueSnapshot {
                pool_id: "pool-a".to_owned(),
                value: 10,
                observed_at_unix_ms: 1_000,
            }],
            hosts: vec![HostResourceSnapshot {
                host_id: "host-a".to_owned(),
                cpu_available_milli: 1_000,
                gpu_available_milli: 1_000,
                io_available_milli: 1_000,
                host_responsiveness_basis_points: 10_000,
                third_party_pressure_basis_points: 0,
                heavy_dispatch_limit: 1,
                active_heavy_dispatches: 0,
                heavy_threshold_milli: actingcommand_policy::DEFAULT_HEAVY_THRESHOLD_MILLI,
            }],
        }
    }

    fn record(scope: FactScope, snapshot: &str, invalidate_on: Vec<EventType>) -> FactRecord {
        FactRecord {
            scope,
            key: "env.theme".to_owned(),
            content: FactContent::Inline {
                value: ContractFactValue::String("Neutral".to_owned()),
            },
            observed_at_unix_ms: 1_000,
            expires_at_unix_ms: Some(5_000),
            ttl_policy: Some(FactTtlPolicy {
                minimum_ms: 1_000,
                maximum_ms: 10_000,
                source: FactTtlSource::DetectorContract,
            }),
            confidence_milli: 900,
            source_detector: "detector.theme".to_owned(),
            source_snapshot_id: snapshot.to_owned(),
            schema_version: "fact.v1".to_owned(),
            resource_bundle_hash: "a".repeat(64),
            invalidate_on,
        }
    }

    #[test]
    fn server_fact_is_shared_and_instance_fact_remains_isolated() {
        let (_root, mut store) = empty_store();
        let issuer = actingcommand_contract::IdentifierIssuer::new().expect("issuer");
        store
            .commit_publish(
                record(
                    FactScope::Server {
                        server_id: "server-a".to_owned(),
                    },
                    "snapshot:server",
                    Vec::new(),
                ),
                1,
                *issuer.mint_event_id().expect("event").transport(),
            )
            .expect("server fact");
        store
            .commit_publish(
                record(
                    FactScope::Instance {
                        instance_id: "instance-a".to_owned(),
                    },
                    "snapshot:instance",
                    Vec::new(),
                ),
                2,
                *issuer.mint_event_id().expect("event").transport(),
            )
            .expect("instance fact");
        let a = store
            .snapshot(
                InstanceFactContext {
                    instance_id: "instance-a".to_owned(),
                    server_id: "server-a".to_owned(),
                    game_id: "game-a".to_owned(),
                },
                2,
            )
            .expect("snapshot a");
        let b = store
            .snapshot(
                InstanceFactContext {
                    instance_id: "instance-b".to_owned(),
                    server_id: "server-a".to_owned(),
                    game_id: "game-a".to_owned(),
                },
                2,
            )
            .expect("snapshot b");
        assert_eq!(a.records.len(), 2);
        assert_eq!(b.records.len(), 1);
    }

    #[test]
    fn event_invalidation_removes_only_the_matching_snapshot() {
        let root = TempDir::new().expect("tempdir");
        let database = Arc::new(
            RuntimeStateStore::open_database(root.path(), b"0123456789abcdef").expect("database"),
        );
        let state =
            Arc::new(RuntimeStateStore::from_database(Arc::clone(&database)).expect("state store"));
        let mut store = store_with_state(state);
        let ledger = GlobalLedger::open_sqlite_candidate(
            actingcommand_ledger::GlobalLedgerConfig::new(root.path(), "fact-preview"),
            database,
        )
        .expect("ledger");
        let issuer = actingcommand_contract::IdentifierIssuer::new().expect("issuer");
        let published = *issuer.mint_event_id().expect("event").transport();
        let trigger = *issuer.mint_event_id().expect("event").transport();
        store
            .commit_publish(
                record(
                    FactScope::Instance {
                        instance_id: "instance-a".to_owned(),
                    },
                    "snapshot:instance",
                    vec![EventType::RuntimeTakeover],
                ),
                1,
                published,
            )
            .expect("publish");
        store.apply_trigger(EventType::RuntimeTakeover, trigger, 2_000);
        assert_eq!(store.active_count(), 0);

        // LIVE-FACT-POOL-v1 specification: source time survives invalidation.
        let old = record(
            FactScope::Instance {
                instance_id: "instance-a".to_owned(),
            },
            "snapshot:old",
            vec![EventType::RuntimeTakeover],
        );
        assert_eq!(
            store
                .preview_observation(
                    &actingcommand_contract::FactObservation {
                        records: vec![old.clone()]
                    },
                    3_000,
                    &ledger,
                )
                .unwrap_err()
                .code(),
            "fact_observation_not_newer"
        );
        let mut fresh = old;
        fresh.observed_at_unix_ms = 2_001;
        assert!(
            store
                .preview_observation(
                    &actingcommand_contract::FactObservation {
                        records: vec![fresh.clone()]
                    },
                    3_000,
                    &ledger,
                )
                .is_ok()
        );
        assert_eq!(
            store
                .preview_observation(
                    &actingcommand_contract::FactObservation {
                        records: vec![fresh]
                    },
                    2_000,
                    &ledger,
                )
                .unwrap_err()
                .code(),
            "fact_observation_in_future"
        );
    }

    #[test]
    fn policy_snapshot_identity_covers_every_evaluator_fact_dimension() {
        let (_root, store) = empty_store();
        let base = EvaluationFacts {
            ledger_position: 1,
            fact_snapshot_id: "caller-snapshot-a".to_owned(),
            facts: vec![ObservedFact {
                scope: ScopeSelector::Instance {
                    instance_id: "instance-a".to_owned(),
                },
                fact_key: "env.theme".to_owned(),
                value: PolicyFactValue::String("Neutral".to_owned()),
                observed_at_unix_ms: 1_000,
                expires_at_unix_ms: Some(2_000),
                confidence_milli: 900,
            }],
            outcomes: vec![ObservedOutcome {
                task_id: "task-a".to_owned(),
                instance_id: "instance-a".to_owned(),
                outcome_key: "completed".to_owned(),
                value: PolicyFactValue::Boolean(false),
                observed_at_unix_ms: 1_000,
                expires_at_unix_ms: None,
                activity_window_id: None,
            }],
            tasks: vec![TaskRuntimeSnapshot {
                task_id: "task-a".to_owned(),
                instance_id: "instance-a".to_owned(),
                last_dispatched_unix_ms: None,
                eligible_since_unix_ms: Some(1_000),
                terminal_state: None,
                completed_window: None,
                last_duration_ms: None,
                failure_streak: None,
                expected_runtime_ms: None,
                expected_runtime_runs: None,
                clock_owed: false,
            }],
            instances: vec![InstanceSnapshot {
                instance_id: "instance-a".to_owned(),
                server_id: "server-a".to_owned(),
                game_id: "game-a".to_owned(),
                host_id: "host-a".to_owned(),
                available: true,
                capability_operation_ids: vec!["operation-a".to_owned()],
                preferred_task_ids: vec!["task-a".to_owned()],
            }],
            priority_offsets: Vec::new(),
        };
        let resources = resources();
        let canonical = store
            .overlay_policy_facts(&base, &resources, 7)
            .expect("canonical facts");

        let mut caller_identity_changed = base.clone();
        caller_identity_changed.fact_snapshot_id = "caller-snapshot-b".to_owned();
        assert_eq!(
            store
                .overlay_policy_facts(&caller_identity_changed, &resources, 99)
                .expect("canonical caller-independent facts")
                .fact_snapshot_id,
            canonical.fact_snapshot_id
        );

        let mut variants = Vec::new();
        let mut changed = base.clone();
        changed.facts[0].confidence_milli = 899;
        variants.push(changed);
        let mut changed = base.clone();
        changed.outcomes[0].value = PolicyFactValue::Boolean(true);
        variants.push(changed);
        let mut changed = base.clone();
        changed.tasks[0].eligible_since_unix_ms = Some(999);
        variants.push(changed);
        let mut changed = base.clone();
        changed.instances[0].server_id = "server-b".to_owned();
        variants.push(changed);
        let mut changed = base.clone();
        changed.instances[0].game_id = "game-b".to_owned();
        variants.push(changed);

        for changed in variants {
            assert_ne!(
                store
                    .overlay_policy_facts(&changed, &resources, 7)
                    .expect("changed facts")
                    .fact_snapshot_id,
                canonical.fact_snapshot_id
            );
        }

        let mut changed_resources = resources.clone();
        changed_resources.pools[0].value += 1;
        assert_ne!(
            store
                .overlay_policy_facts(&base, &changed_resources, 7)
                .expect("changed resources")
                .fact_snapshot_id,
            canonical.fact_snapshot_id
        );
    }

    #[test]
    fn fact_tombstones_compact_in_memory_without_losing_durable_rejection() {
        use actingcommand_contract::{
            AuditInput, EventAction, EventActor, EventDraft, EventLinksDraft, EventOrigin,
            EventSeverity, EventSource, FactPayloadDraft, OriginModule, RuntimePayloadDraft,
        };
        use actingcommand_ledger::{GlobalLedgerConfig, Sha256SecretFingerprinter};
        let root = TempDir::new().expect("tempdir");
        let database = Arc::new(
            RuntimeStateStore::open_database(root.path(), b"0123456789abcdef").expect("database"),
        );
        let state =
            Arc::new(RuntimeStateStore::from_database(Arc::clone(&database)).expect("state store"));
        let ledger = GlobalLedger::open_sqlite_candidate(
            GlobalLedgerConfig::new(root.path(), "fact-compaction"),
            database,
        )
        .expect("ledger");
        let mut store = store_with_state(Arc::clone(&state));
        let issuer = actingcommand_contract::IdentifierIssuer::new().expect("issuer");
        let fingerprinter =
            Sha256SecretFingerprinter::new(b"fact-compaction-specification").expect("salt");
        let scope = FactScope::Instance {
            instance_id: "instance-a".to_owned(),
        };
        let mut first = None;

        for index in 0..(MAX_RECENT_FACT_TOMBSTONES + 32) {
            let snapshot = format!("snapshot:compaction-{index}");
            let fact = record(scope.clone(), &snapshot, vec![EventType::RuntimeTakeover]);
            first.get_or_insert_with(|| fact.clone());
            let published = EventDraft::new(
                issuer.mint_event_id().expect("publish event"),
                1_000,
                EventSeverity::Info,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::FactStore,
                    EventActor::Runtime,
                ),
                EventLinksDraft::default(),
                FactPayloadDraft::published(fact, AuditInput::new()).into(),
            )
            .sanitize(&fingerprinter)
            .expect("publish draft");
            ledger.append(published).expect("publish original fact");
            let trigger = EventDraft::new(
                issuer.mint_event_id().expect("trigger event"),
                2_000 + index as u64,
                EventSeverity::Info,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                ),
                EventLinksDraft::default(),
                RuntimePayloadDraft::takeover(EventAction::RuntimeTakeover, AuditInput::new())
                    .into(),
            )
            .sanitize(&fingerprinter)
            .expect("trigger draft");
            ledger.append(trigger).expect("original trigger");
            store.synchronize(&ledger).expect("derive invalidation");
            for pending in store.pending_invalidations() {
                let work = store
                    .prepare_invalidation(&ledger, &pending)
                    .expect("prepare tombstone");
                let draft = EventDraft::new(
                    issuer.mint_event_id().expect("invalidation event"),
                    2_000 + index as u64,
                    EventSeverity::Info,
                    EventOrigin::new(
                        EventSource::Runtime,
                        OriginModule::FactStore,
                        EventActor::Runtime,
                    ),
                    EventLinksDraft::default(),
                    FactPayloadDraft::invalidated(pending.data.clone(), AuditInput::new()).into(),
                )
                .sanitize(&fingerprinter)
                .expect("invalidation draft");
                let event = ledger
                    .append_transaction(draft, Box::new(work))
                    .expect("joint invalidation");
                store
                    .acknowledge_generated_invalidation(&pending.data, event.sequence())
                    .expect("acknowledge committed tombstone");
            }
        }

        assert_eq!(store.invalidated.len(), MAX_RECENT_FACT_TOMBSTONES);
        assert_eq!(store.active_count(), 0);
        let first = first.expect("first fact");
        assert_eq!(
            store
                .preview_publish(&first, &ledger)
                .expect_err("compacted tombstone must still reject republish")
                .code(),
            "fact_source_snapshot_invalidated"
        );

        drop(store);
        let recovered = InstanceFactStore::recover(&ledger, state).expect("replay original facts");
        assert_eq!(
            recovered
                .preview_publish(&first, &ledger)
                .expect_err("durable tombstone must survive projection reconstruction")
                .code(),
            "fact_source_snapshot_invalidated"
        );
    }
}
