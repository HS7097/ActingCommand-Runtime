// SPDX-License-Identifier: AGPL-3.0-only

//! #422 LN-7c O (`rd-1026/ln7c/final-query.md` §2, §7 row O): the open reads the owner records
//! of the two latest owner epochs, and of each older owner a start may still close, instead of
//! every owner record of the history.
//!
//! A start writes the first records of its owner epoch before its start record: its capacity
//! sample, its prior-epoch imports and closes and its startup recovery come first, then
//! `runtime.started` or `runtime.takeover`. So the read takes the owner records after the start
//! before the latest one (the type index, `sequence > ?`), then reads back, a chunk at a time
//! and each chunk a forward read of the same index, to the first record of the owner that window
//! begins with. The read is then a suffix of the history that begins where an owner took over,
//! with the owner record right before it (the owner that ended there). When a start still closes
//! the scopes of that ended owner, or it is the owner before the latest one, it is read back the
//! same way, from its last record to its first, and so on. A later start may have resumed the
//! closes of an owner further back, across starts that wrote nothing but their first record.
//!
//! Applied in ledger order, the suffix gives each owner whose records all lie in it the state the
//! whole history gives it: its epochs, end and reopening, its import, the closes of its scopes and
//! their writer, its quiescences, and through its epochs its scope sources and releases. Each
//! retained owner (`retained_owners`) is such an owner when its first record in the suffix is its
//! first in the history, which one of two things shows (`placed`):
//! - its first block in the suffix holds a start record: no record of it precedes that start's own
//!   records;
//! - that record is the first its writer captured (capture number 1; the numbers count from 1 for
//!   each writer that opens). Every owner record of a start passes the capture queue but its
//!   prior-epoch facts, which follow one that did, so the owner has no earlier record. This places
//!   the owner of a start that failed before it wrote its start record: its first record is its
//!   capacity sample.
//!
//! A retained owner the read cannot place so (records of it a later start imported from a dump,
//! after another start's, without either) makes the open read every owner record and say so
//! (`LedgerOpenTiming::owner_read_full`, which actingd prints as one stdout line).
//!
//! A ledger dump an earlier run left (at the dump path or the fallback path) makes the open read
//! every owner record too, and say so: the open imports the dump after this read, and the owner
//! the dump names may precede the bounded read (review F2). Dumps follow only a failed write, so
//! this costs one full read on those starts.
//!
//! The read of every owner record is not held to the open's deadline: its work grows with the
//! history, so a deadline of fixed length would in time refuse every start that needs it. It ends
//! with the history, a page at a time, and the time it took is given back to the open's reads
//! after it ([`OwnerRead::beyond_deadline`]). It says so as it starts and again as it goes on
//! ([`LedgerOwnerReadLine`]), so that a long one is told from an open that stands still.

use super::open::OWNER_TYPES;
use super::*;
use crate::global::LedgerOwnerReadReport;
use crate::global::history::{HistorySelection, read_clock};
use crate::global::storage::{DurableStorage, EventStore};
use actingcommand_contract::{EventQuery, PriorEpochCloseFact};
use std::time::{Duration, Instant};

/// The capture number of the first record a writer captures (`contracts/ledger-observer.md` §8.1).
const FIRST_CAPTURE: u64 = 1;

/// The least time between two lines of the read of every owner record; it is looked at after each
/// page, so a read that says nothing for much longer waits for one page.
const OWNER_READ_LINE_EVERY: Duration = Duration::from_secs(30);

/// The owner records the open reads, in ledger order, and why they are every owner record of the
/// history: the bounded read could not place an owner (`RetentionIndex::placed`), found no owner
/// record after the start before the latest one, or a dump was present.
pub(super) struct OwnerRead {
    pub(super) records: Vec<PersistedEvent>,
    pub(super) full: Option<OwnerReadFull>,
    /// How long the read of every owner record took, which the open's deadline does not count.
    pub(super) beyond_deadline: Duration,
}

impl OwnerRead {
    /// A read the open's deadline held.
    fn within_deadline(records: Vec<PersistedEvent>) -> Self {
        Self {
            records,
            full: None,
            beyond_deadline: Duration::ZERO,
        }
    }
}

/// One owner's block read back from a sequence: its owner records before that sequence, in
/// ledger order, and the owner record right before them (`None` at the history's start).
struct Block {
    records: Vec<PersistedEvent>,
    before: Option<PersistedEvent>,
}

impl RetentionIndex {
    /// #422 LN-7c O: why the open read every owner record (it could not place a retained owner,
    /// or a dump was present), `None` when it did not.
    pub(in crate::global) fn owner_read_full(&self) -> Option<OwnerReadFull> {
        self.owner_read_full
    }

    /// The owner changes, ends, imports, closes and writers of `records` alone, in ledger order.
    pub(super) fn owners_of<'a>(
        records: impl IntoIterator<Item = &'a PersistedEvent>,
        starts: &[u64],
    ) -> Self {
        let mut index = Self {
            latest_start: starts.last().copied(),
            ..Self::default()
        };
        for event in records {
            index.apply_selected(event);
        }
        index
    }

    /// Whether one of the records this index was built of names `owner`.
    fn names(&self, owner: OwnerEpoch) -> bool {
        self.owner_epochs.values().any(|epoch| *epoch == owner)
    }

    /// Whether the first of `records` (owner records this index was built of, in ledger order)
    /// that names `owner` is its first in the whole history: its first block here (from its first
    /// change to the next change) holds one of `starts`, or that record is the first its writer
    /// captured (the module comment).
    fn placed(&self, owner: OwnerEpoch, records: &[PersistedEvent], starts: &[u64]) -> bool {
        let mut changes = self.owner_epochs.iter();
        let Some((first, _)) = changes.find(|(_, epoch)| **epoch == owner) else {
            return false;
        };
        let end = changes.next().map_or(u64::MAX, |(next, _)| *next);
        starts.iter().any(|start| first < start && *start < end)
            || records
                .binary_search_by_key(first, PersistedEvent::sequence)
                .ok()
                .and_then(|at| records[at].capture())
                .is_some_and(|capture| capture.capture_seq == FIRST_CAPTURE)
    }
}

/// The subjects the first block closed. Between two published starts, a start placed by its
/// first capture may have stopped before it wrote anything for a subject the next start
/// resumed. Follow those facts across the gap, no further than the next start record.
fn closed_across_gap(
    records: &[PersistedEvent],
    owner: OwnerEpoch,
    starts: &[u64],
) -> BTreeSet<OwnerEpoch> {
    let first = &records[0];
    let next = starts.partition_point(|start| *start < first.sequence());
    let through = starts.get(next).filter(|_| {
        next > 0
            && first
                .capture()
                .is_some_and(|capture| capture.capture_seq == FIRST_CAPTURE)
    });
    let block = records
        .iter()
        .take_while(|event| recorded_owner(*event) == Some(owner))
        .count();
    let end = through.map_or(block, |start| {
        block.max(records.partition_point(|event| event.sequence() < *start))
    });
    records[..end]
        .iter()
        .filter_map(super::prior_epoch::fact)
        .map(|fact| match fact {
            PriorEpochCloseFact::OwnerImported(import) => import.evidence.subject,
            PriorEpochCloseFact::ScopeClosed(close) => close.subject.owner,
        })
        .collect()
}

/// Workflow #285 R1: the starts whose owner records [`owners_ahead`] reads at first. The next start
/// closes what the latest owner left and the subjects that one may have begun on; the owner before it
/// had subjects of its own; and the first owner of the stretch is never seen whole.
const STARTS_READ_AT_FIRST: usize = 4;

/// Workflow #285 (`contracts/ledger-maintenance.md`, "What a reclaim would let go"): what the next start
/// needs of the owner records, as [`owners_ahead`] finds it without a writer.
pub(in crate::global) struct OwnersAhead {
    /// The first record of the owner epochs it still settles: of the owners this ledger's writer keeps
    /// (`retained_owners`) and of those a writer that has written nothing yet closes
    /// (`prior_epoch_owners`). `None`: no record names an owner.
    pub(in crate::global) first_to_settle: Option<u64>,
    /// Its open reads no owner record before this one, and may read each from here on
    /// ([`open_reads_from`]).
    pub(in crate::global) read_from: u64,
}

/// Workflow #285: whether the open reads the records of `event_type` as owner records (`OWNER_TYPES`).
pub(in crate::global) fn read_for_owners(event_type: EventType) -> bool {
    OWNER_TYPES.contains(&event_type)
}

/// Workflow #285: [`OwnersAhead`]. `starts` are the sequences of the starts in ledger order; no page of
/// the open's history reads has more than `page_rows` rows; `page` gives the next records of a type in
/// `after < sequence <= through`, in ledger order, none once there is no more. It reads the owner
/// records of the latest starts, and of twice as many until each of the owners to settle is placed as
/// the open places it (`RetentionIndex::placed`) and the owner record each block of the open's read ends
/// at is among them; of the whole history at last, which tells everything.
pub(in crate::global) fn owners_ahead(
    starts: &[u64],
    head: u64,
    page_rows: u64,
    mut page: impl FnMut(EventType, (u64, u64)) -> GlobalLedgerResult<Vec<PersistedEvent>>,
) -> GlobalLedgerResult<OwnersAhead> {
    let issuer = actingcommand_contract::IdentifierIssuer::new()
        .map_err(|_| invalid(LedgerCode::PriorEpochIdentifierFailed.code()))?;
    let next_writer = *issuer
        .mint_owner_epoch()
        .map_err(|_| invalid(LedgerCode::PriorEpochIdentifierFailed.code()))?
        .transport();
    let mut reach = STARTS_READ_AT_FIRST;
    loop {
        let after = starts
            .len()
            .checked_sub(reach)
            .map_or(0, |index| starts[index]);
        let mut records = Vec::new();
        for event_type in OWNER_TYPES {
            let mut cursor = after;
            while cursor < head {
                let read = page(event_type, (cursor, head))?;
                let Some(last) = read.last().map(PersistedEvent::sequence) else {
                    break;
                };
                cursor = last;
                records.extend(
                    read.into_iter()
                        .filter(|event| recorded_owner(event).is_some()),
                );
            }
        }
        records.sort_by_key(PersistedEvent::sequence);
        let index = RetentionIndex::owners_of(&records, starts);
        let mut owners = index.retained_owners();
        owners.extend(index.prior_epoch_owners(next_writer));
        let whole = after == 0;
        let placed = whole
            || owners
                .iter()
                .all(|owner| index.names(*owner) && index.placed(*owner, &records, starts));
        let read_from = open_reads_from(&records, whole, starts, page_rows);
        let (true, Some(read_from)) = (placed, read_from) else {
            reach = reach.saturating_mul(2);
            continue;
        };
        return Ok(OwnersAhead {
            first_to_settle: owners
                .iter()
                .flat_map(|owner| index.owner_ranges(*owner, head))
                .map(|(first, _)| first)
                .min(),
            read_from,
        });
    }
}

/// Workflow #285 (`contracts/ledger-maintenance.md`, rule `read_back_by_start`): from where on the next
/// open reads the owner records. It follows [`EventStore::owner_records`] step by step: the records
/// after the start before the latest one, then block after block back from there for as long as that read
/// goes on, each with the chunks [`EventStore::owner_block`] takes ([`block_read_from`]); 1 where it
/// reads back to the history's start or every owner record of it. The two are one definition in two
/// places, since the one is the open of every start and the other must not write. Whoever changes where
/// that read begins, what it goes on or ends by or how it takes its chunks changes this function, and
/// `reclaim::plan::RULE_VERSION` goes up with it; `gate_ln7c_o` (`compared`) holds them to each other.
///
/// `records` are the owner records after some start, or those of the `whole` history, in ledger order.
/// `None`: they begin too late to tell.
fn open_reads_from(
    records: &[PersistedEvent],
    whole: bool,
    starts: &[u64],
    page_rows: u64,
) -> Option<u64> {
    let Some(after) = starts.len().checked_sub(2).map(|index| starts[index]) else {
        return Some(1);
    };
    let mut from = after.saturating_add(1);
    let mut read_from = from;
    let mut end = records.partition_point(|event| event.sequence() < from);
    let mut owner = records.get(end).and_then(recorded_owner);
    while let Some(current) = owner {
        let Some(at) = records[..end]
            .iter()
            .rposition(|event| recorded_owner(event) != Some(current))
        else {
            // The block begins with the history, and the read of it ends there.
            return whole.then_some(1);
        };
        let before = &records[at];
        read_from = read_from.min(block_read_from(from, before.sequence(), page_rows));
        let suffix = &records[at + 1..];
        let index = RetentionIndex::owners_of(&records[at..], starts);
        let retained = index.retained_owners();
        let ended = recorded_owner(before);
        let further = retained
            .iter()
            .filter(|kept| !index.names(**kept))
            .copied()
            .collect::<BTreeSet<_>>();
        if ended.is_some_and(|ended| retained.contains(&ended))
            || !further.is_empty() && further.is_subset(&closed_across_gap(suffix, current, starts))
        {
            from = before.sequence().saturating_add(1);
            end = at + 1;
            owner = ended;
            continue;
        }
        if retained
            .iter()
            .all(|kept| index.placed(*kept, suffix, starts))
        {
            return Some(read_from);
        }
        break;
    }
    // It names no owner or cannot place one: the open reads every owner record.
    Some(1)
}

/// The first sequence [`EventStore::owner_block`] can have read of the block that ends right before
/// `from`, when the owner record at `before` ends the read of it. Its chunks begin with a page's rows
/// and double, and the last one goes on past `before`. All but the last together do not reach it: they
/// are `from - before - 1` sequences at most, and the last one is as long as they are and one page more.
/// So none begins more than twice that and one page before `from`. This is so for any page of up to
/// `page_rows` rows, and is given for all of them: the start may run under another
/// `ledger_observer.history_page_rows` than the plan was made under, and fewer rows do not always read
/// less far back.
fn block_read_from(from: u64, before: u64, page_rows: u64) -> u64 {
    let short_of_it = from.saturating_sub(before).saturating_sub(1);
    from.saturating_sub(short_of_it.saturating_mul(2).saturating_add(page_rows))
        .max(1)
}

impl<B: DurableStorage> EventStore<B> {
    /// #422 LN-7c O: the owner records of the open (the module comment): those of the two latest
    /// owner epochs and of each older owner a start may still close, or, when a retained owner
    /// cannot be placed or `dump_present` (a dump this open imports), every owner record.
    /// `starts` are the sequences of the starts (`runtime.started`, `runtime.takeover`) in ledger
    /// order. The bounded read stops at `deadline`; the read of every owner record does not, and
    /// says to `report` how it goes.
    ///
    /// Workflow #285: a reclaim keeps what this read and its blocks read, by [`open_reads_from`],
    /// which goes the same way and changes with them.
    pub(super) fn owner_records(
        &self,
        starts: &[u64],
        dump_present: bool,
        deadline: Option<Instant>,
        report: Option<&LedgerOwnerReadReport>,
    ) -> GlobalLedgerResult<OwnerRead> {
        let head = self.backend.head();
        #[cfg(test)]
        if FULL_OWNER_READ.with(std::cell::Cell::get) {
            return Ok(OwnerRead::within_deadline(
                self.owner_range(1, head, deadline)?,
            ));
        }
        // Without a start before the latest one, the window is the whole history.
        let Some(after) = starts.len().checked_sub(2).map(|index| starts[index]) else {
            return Ok(OwnerRead::within_deadline(
                self.owner_range(1, head, deadline)?,
            ));
        };
        // Review F2: the dump's owner may precede the bounded read.
        if dump_present {
            return self.every_owner_record(OwnerReadFull::DumpPresent, report);
        }
        let mut from = after.saturating_add(1);
        let mut records = self.owner_range(from, head, deadline)?;
        let mut owner = records.first().and_then(recorded_owner);
        while let Some(current) = owner {
            let block = self.owner_block(current, from, deadline)?;
            let mut suffix = block.records;
            suffix.append(&mut records);
            records = suffix;
            let Some(before) = block.before else {
                // The history begins with this block: these are its owner records, every one.
                return Ok(OwnerRead::within_deadline(records));
            };
            let index = RetentionIndex::owners_of(std::iter::once(&before).chain(&records), starts);
            let retained = index.retained_owners();
            let ended = recorded_owner(&before);
            // Retained subjects further back than `before`, across any interrupted starts.
            let further = retained
                .iter()
                .filter(|kept| !index.names(**kept))
                .copied()
                .collect::<BTreeSet<_>>();
            if ended.is_some_and(|ended| retained.contains(&ended))
                || !further.is_empty()
                    && further.is_subset(&closed_across_gap(&records, current, starts))
            {
                // A start may still close the scopes of the owner the suffix's first one ended,
                // or it is the owner before the latest, or it stands between the suffix and a
                // retained owner: its block is read back too.
                from = before.sequence().saturating_add(1);
                owner = ended;
                continue;
            }
            if retained
                .iter()
                .all(|kept| index.placed(*kept, &records, starts))
            {
                records.insert(0, before);
                return Ok(OwnerRead::within_deadline(records));
            }
            break;
        }
        self.every_owner_record(OwnerReadFull::OwnerInNoStartEpoch, report)
    }

    /// Every owner record of the history, read for `reason`: to the history's end however long
    /// it takes, and how long it took (the module comment). `report` hears that it starts, then
    /// how far it is, a line each [`OWNER_READ_LINE_EVERY`] at most.
    fn every_owner_record(
        &self,
        reason: OwnerReadFull,
        report: Option<&LedgerOwnerReadReport>,
    ) -> GlobalLedgerResult<OwnerRead> {
        let head = self.backend.head();
        let say = |through: Option<u64>| {
            if let Some(report) = report {
                report(&LedgerOwnerReadLine {
                    reason,
                    through,
                    head,
                });
            }
        };
        let started = read_clock();
        say(None);
        #[cfg(test)]
        crate::global::history::set_read_clock_ahead_for_test(
            FULL_READ_TAKES.with(std::cell::Cell::get),
        );
        let mut said = started;
        let records = self.owner_pages(1, head, None, |through| {
            let now = read_clock();
            if now.saturating_duration_since(said) >= OWNER_READ_LINE_EVERY {
                said = now;
                say(Some(through));
            }
        })?;
        Ok(OwnerRead {
            records,
            full: Some(reason),
            beyond_deadline: read_clock().saturating_duration_since(started),
        })
    }

    /// The block of `owner` that ends right before `from`, read back a chunk at a time, each a
    /// forward read of the type index: the first chunk the `ledger_observer.history_page_rows`
    /// sequences before `from`, each next chunk twice as many. The block ends at the first owner
    /// record of another owner, or at the history's start. How far before that record the last chunk
    /// begins at most is [`block_read_from`]'s to say, for a reclaim.
    fn owner_block(
        &self,
        owner: OwnerEpoch,
        from: u64,
        deadline: Option<Instant>,
    ) -> GlobalLedgerResult<Block> {
        let mut span = u64::try_from(self.history_page_rows)
            .unwrap_or(u64::MAX)
            .max(1);
        let mut chunks = Vec::new();
        let mut through = from;
        while through > 1 {
            let lo = through.saturating_sub(span).max(1);
            let mut chunk = self.owner_range(lo, through - 1, deadline)?;
            if let Some(position) = chunk
                .iter()
                .rposition(|event| recorded_owner(event) != Some(owner))
            {
                chunks.push(chunk.split_off(position + 1));
                return Ok(Block {
                    records: chunks.into_iter().rev().flatten().collect(),
                    before: chunk.pop(),
                });
            }
            chunks.push(chunk);
            through = lo;
            span = span.saturating_mul(2);
        }
        Ok(Block {
            records: chunks.into_iter().rev().flatten().collect(),
            before: None,
        })
    }

    /// The owner records (`OWNER_TYPES` records that name an owner) from `from` through
    /// `through`, in ledger order, read by the type index.
    fn owner_range(
        &self,
        from: u64,
        through: u64,
        deadline: Option<Instant>,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        self.owner_pages(from, through, deadline, |_| {})
    }

    /// [`Self::owner_range`], telling `going_on` the last sequence of each full page once it is
    /// read.
    fn owner_pages(
        &self,
        from: u64,
        through: u64,
        deadline: Option<Instant>,
        going_on: impl FnMut(u64),
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        let query = EventQuery {
            event_types: OWNER_TYPES.to_vec(),
            from_sequence: Some(from),
            to_sequence: Some(through),
            ..EventQuery::default()
        };
        self.history_until(deadline).select_where(
            &HistorySelection::of(&query),
            |event| recorded_owner(event).is_some(),
            going_on,
        )
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the opens on this thread read every owner record, as before LN-7c O.
    static FULL_OWNER_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests: how much time passes on this thread's `read_clock` while an open reads every owner
    /// record because it cannot bound its read.
    static FULL_READ_TAKES: std::cell::Cell<Duration> =
        const { std::cell::Cell::new(Duration::ZERO) };
    /// Tests: the owner state of the latest open on this thread, and whether it read every owner
    /// record.
    static OPENED: std::cell::RefCell<Option<(OwnerState, bool)>> =
        const { std::cell::RefCell::new(None) };
}

/// Tests: whether the opens on this thread read every owner record (today's read before
/// LN-7c O), the reference the bounded read is compared with.
#[cfg(test)]
pub(in crate::global) fn read_every_owner_record_for_test(every: bool) {
    FULL_OWNER_READ.with(|cell| cell.set(every));
}

/// Tests: from now on the read of every owner record of an open on this thread that cannot bound
/// its read takes `takes` longer, without a wait; `Duration::ZERO` restores the wall clock.
#[cfg(test)]
pub(in crate::global) fn full_owner_read_takes_for_test(takes: Duration) {
    crate::global::history::set_read_clock_ahead_for_test(Duration::ZERO);
    FULL_READ_TAKES.with(|cell| cell.set(takes));
}

/// Tests: the owner state of the latest open on this thread, and whether it read every owner
/// record.
#[cfg(test)]
pub(in crate::global) fn take_opened_owner_state_for_test() -> Option<(OwnerState, bool)> {
    OPENED.with(|cell| cell.borrow_mut().take())
}

/// Tests: what an open keeps of the owners a start may still close.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(in crate::global) struct OwnerState {
    /// `retained_owners`.
    pub(in crate::global) retained: BTreeSet<OwnerEpoch>,
    /// The owners whose scopes a writer that has written nothing yet closes
    /// (`prior_epoch_owners`).
    pub(in crate::global) next_closes: BTreeSet<OwnerEpoch>,
    pub(in crate::global) owners: BTreeMap<OwnerEpoch, OwnerFacts>,
}

/// Tests: what an open keeps of one retained owner.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(in crate::global) struct OwnerFacts {
    /// Its epochs: the sequence ranges in which it is the recorded owner.
    pub(in crate::global) epochs: Vec<(u64, u64)>,
    pub(in crate::global) end: Option<u64>,
    pub(in crate::global) reopened: bool,
    pub(in crate::global) import:
        Option<(TerminalEvent, actingcommand_contract::PriorEpochOwnerImport)>,
    pub(in crate::global) closes: BTreeMap<
        actingcommand_contract::PriorEpochScope,
        (TerminalEvent, actingcommand_contract::PriorEpochScopeClose),
    >,
    pub(in crate::global) writer: Option<OwnerEpoch>,
    pub(in crate::global) quiescences: BTreeMap<InstanceId, TerminalEvent>,
    pub(in crate::global) scope_sources:
        BTreeMap<actingcommand_contract::PriorEpochScope, (TerminalEvent, u64)>,
    pub(in crate::global) released_leases: BTreeMap<(InstanceId, LeaseId), TerminalEvent>,
}

#[cfg(test)]
impl RetentionIndex {
    /// Tests: keeps this open's owner state for `take_opened_owner_state_for_test`.
    pub(super) fn keep_owner_state_for_test(&self, head: u64) {
        let state = self.owner_state(head);
        OPENED.with(|cell| *cell.borrow_mut() = Some((state, self.owner_read_full.is_some())));
    }

    fn owner_state(&self, head: u64) -> OwnerState {
        let subject = |scope: &ClosureScope| actingcommand_contract::PriorEpochScope {
            owner: scope.owner,
            instance: scope.instance,
            run: scope.run,
            lease: scope.lease,
            request: scope.request,
            correlation: scope.correlation,
        };
        let retained = self.retained_owners();
        let owners = retained
            .iter()
            .map(|owner| {
                let facts = OwnerFacts {
                    epochs: self.owner_ranges(*owner, head),
                    end: self.owner_ends.get(owner).copied(),
                    reopened: self.reopened_owners.contains(owner),
                    import: self.owner_imports.get(owner).cloned(),
                    closes: self
                        .prior_epoch_closes
                        .iter()
                        .filter(|(scope, _)| scope.owner == *owner)
                        .map(|(scope, close)| (subject(scope), close.clone()))
                        .collect(),
                    writer: self.prior_epoch_writers.get(owner).copied(),
                    quiescences: self
                        .quiescent_instances
                        .iter()
                        .filter(|((epoch, _), _)| epoch == owner)
                        .map(|((_, instance), close)| (*instance, *close))
                        .collect(),
                    scope_sources: self
                        .scope_sources
                        .iter()
                        .filter(|(scope, _)| scope.owner == *owner)
                        .map(|(scope, source)| (subject(scope), *source))
                        .collect(),
                    released_leases: self
                        .released_leases
                        .iter()
                        .filter(|((epoch, _, _), _)| epoch == owner)
                        .map(|((_, instance, lease), release)| ((*instance, *lease), *release))
                        .collect(),
                };
                (*owner, facts)
            })
            .collect();
        let writer = *actingcommand_contract::IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_owner_epoch()
            .expect("a writer epoch with no record")
            .transport();
        OwnerState {
            retained,
            next_closes: self.prior_epoch_owners(writer),
            owners,
        }
    }
}
