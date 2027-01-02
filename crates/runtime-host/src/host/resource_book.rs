// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B1 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
//! `contracts/instance-fact-store.md`, "Resource book facts"): the host side of an instance's
//! resource book `session.book`, whose format is the contract crate's
//! (`actingcommand_contract::ResourceBook`).
//!
//! - **Write.** [`HostShared::edit_resource_book_under_gate`] reads the instance's record and the
//!   active record of each key it is given or the book holds, lets its caller change rows and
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
//!   bookings and adjustments, the confirmations its bookings count, whether it is a dispatch of a
//!   catalog task, whether it failed at its entry), the records its end published, and the outcome
//!   its terminal selects.
//! - **Outside a run** ([`HostShared::stop_resource_book`]): the start ends every row in force of
//!   every instance whose book the store holds (`restart`, ruling 7); a client's pause of the
//!   instance (a takeover, `takeover`) and every input no run sent on it (a client's `Input`, a
//!   Lab operation's, ruling 7) end its rows in force (`outside_input`).
//!
//! What costs nothing where no book is used: until the store holds a book or a package that books
//! is prepared on this host ([`BookUse`]), no run notes anything for a book, no run's end, input or
//! pause reads or takes anything for one, and no record of a run differs. Once books are in use, a
//! run of a package that books nothing on an instance that holds no book reads whether it holds one
//! and nothing more, but when it read a key itself and may have changed it after: then its end is a
//! move of the instance in memory, never a book (the coordinator's rulings of 12-20, ruling 19); an
//! input or a pause reads the instance's book and stops there unless it holds a row in force (the
//! second fix round's ruling 16).
//!
//! A stored book the format cannot read is told once (the second fix round's ruling 14): the first
//! path that meets it (a run's end, a stop, the Runtime's write) replaces it whole by the book it
//! writes, an empty one when it writes nothing else, and records one Warning
//! `resource_book_record_unreadable`.
//!
//! Nothing that goes wrong in a book's write changes a run's terminal or stops the host (rulings 5
//! and 8): every failure of the book's own path (a refusal of the store, a lock, the clock, a row
//! the format cannot take, a confirmation that could not be counted) is one Warning
//! `resource_book_unwritten` naming its cause and, where it could write, the key's row stopped;
//! an underflow is one Warning `resource_book_underflow`. A fatal failure (a broken store, ledger
//! or lock, which every other path meets too) latches the Runtime as every fact publication's does,
//! after the run's terminal is committed. No record or log line names an amount.
//!
//! Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3; `contracts/resource-readings.md`,
//! "Reconciliation"): a successful run's end compares each real reading it publishes with the row
//! in force of the key, planned by `crate::resource_booking` in the same write as its book:
//!
//! - **Before the first record is published** ([`HostShared::book_reconciliation_bases`]): of the
//!   keys the run reads, the instance's book is read and, for each key whose row is in force, the
//!   event of the key's record, which the run's first record of the key replaces. Nothing more is
//!   read where no such row is in force (ruling 20).
//! - **Before the gate** ([`HostShared::run_book_before_gate`]): for each key whose first record was
//!   such a reading, how it is compared, from the catalog in force under the policy lock
//!   ([`HostShared::book_rules`]): exactly, or in a range by the one rule of regeneration of its
//!   pools of exactly the instance's scope and the capacity an evaluation holds them to now; and
//!   (Workflow #522 BOOK-B4a-1, the coordinator's rulings of 12-26, ruling 6) when a timeline reset of
//!   that catalog last cleared the key by the reading's frame: a row based before it is not compared.
//! - **After the terminal** ([`HostShared::record_book_notes`]): one Warning `resource_book_drift`
//!   per reading that did not match, under the run's links, naming how far outside its expectation
//!   it lay; the daemon's log line names no number (ruling 23). Workflow #515, since 0.12.205: and
//!   one Info `resource_book_matched` per reading that did, so that a match is told apart from a
//!   reading compared with nothing; it holds no number at all.
//!
//! What goes wrong on this path (a lock, the catalog, the clock) is one Warning
//! `resource_book_unwritten` caused by it, and nothing of it is compared; the readings, the run's
//! terminal, its records and the host go on as they would without it (ruling 26).
//!
//! Workflow #522 BOOK-B4a-3 (the coordinator's rulings of 12-26; `contracts/resource-readings.md`,
//! "Bookings", *Read by the scheduler*): the first reader. Where `scheduling.resource_book.enabled` is
//! on (off by default), an evaluation and the admission of its intents are given the instance's
//! book ([`HostShared::give_resource_books_under_gate`]). The book is written the same whether the
//! switch is on or off. What it cannot be trusted for is noted beside it, in memory
//! ([`BookDoubt`]): a write that failed ([`HostShared::doubt_book`]), a stored book that could not be
//! read, and the keys booked when the switch was turned off (`BookUse::note_switched`); each of those
//! keys is unknown until it is read again.
//!
//! Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5, A;
//! `contracts/runtime-interface.md`, "The pools of an application"): the second reader, a view of the
//! pools asked for the book ([`HostShared::viewed_book_under_gate`]). Both read the book by one
//! function that changes nothing ([`HostShared::look_at_book_under_gate`]); what a look settles (a lost
//! book met, one read again, a switch turned off long enough) the evaluation's path alone notes
//! ([`HostShared::given_rows_under_gate`]), so that looking at a view never moves what the next
//! evaluation reads.
//!
//! Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b): two things a run's end does
//! for the gates that let a run spend to count on the book (BOOK-B4b-4b below reads them).
//!
//! - **Its dispatch is noted as it is made** ([`HostShared::note_book_dispatch`],
//!   [`HostShared::note_book_package`]): whether it told its run to make one turn, which with how its
//!   package makes its turns says what of them its bookings count
//!   (`crate::resource_booking::CountedTurns`), and the keys its catalog task changes by the catalog
//!   it was judged by, so a catalog put in force while it runs hides none of them
//!   ([`HostShared::run_catalog_keys`]).
//! - **What it found and booked** is noted with its package's content once the book's write is made
//!   ([`BookUse::note_proof`], `crate::book_proof`), in memory only: a start knows none.
//!
//! Workflow #522 BOOK-B4b, the chain's head (the coordinator's rulings of 12-26 on B4b, supplement F;
//! `contracts/resource-readings.md`, "Bookings", *In a chain*): the head of a chain declares in the
//! catalog what the whole chain takes, and a step after it takes and books it. Which keys a run only
//! hands on is read at its end, before the gate ([`HostShared::handed_on_keys`]), from memory alone:
//! the catalog in force and what each step's package books, as the policy host's table of the bound
//! packages read it. What cannot be told that way is as before: the run stops the key's row.
//!
//! Workflow #522 BOOK-B4b-2 (the coordinator's rulings of 12-26 on B4b, question 6): a run that books or
//! adjusts a key books what the key regenerated since its row was last set too. The rule is the one its
//! readings are compared by, read with it before the gate ([`HostShared::book_rules`]), and the run's
//! begin is its activity's; `crate::resource_booking` counts by them. A key of no such rule books its
//! changes alone.
//!
//! Workflow #522 BOOK-RB (the coordinator's rulings of 12-27 on B4b, supplement I;
//! `contracts/resource-readings.md`, "Bookings", *Read back*): a package that takes an unknown amount of
//! a key and shows the balance after leaves the key to its own later reading. **Only where the
//! instance's switch is on**: off, nothing of the following is noted and a run's end is what it was.
//!
//! - **As such a run is dispatched** ([`HostShared::note_read_back_keys`]): which keys its package
//!   leaves so, by the operation that changes them; such a package brings books into use as one that
//!   books does.
//! - **As it goes** ([`RunBookCell::note_effect`], [`RunBookCell::note_own_reading`]): where its presses
//!   of those operations and its readings of those keys stand among the frames it handed to recognition.
//! - **At its end** (`crate::resource_booking`, "Read back"): a row on its last reading, when that came
//!   after its last press and the run did not end `busy`; on an instance that holds no book too.
//!
//! Workflow #522 BOOK-B4b-4a (since 0.12.198; `contracts/resource-readings.md`, "Bookings"): two ends that
//! left a row in force though the run may have changed its key unbooked. **Both write only where the
//! instance's switch is on**, read as the run ends: off, the book is written as it was without them, and
//! what it holds is doubted in memory instead ([`BookDoubt`]), so a switch turned on later finds no such
//! row to go by.
//!
//! - **An end without a terminal** ([`BookUntilTerminal`]). The book is written beside the run's
//!   terminal, so a run whose main package had started and which ends without one (its lease gone, a
//!   failure that writes none, a panic) would write nothing of what it did. Every row in force of the
//!   instance ends then (`run_unbooked`, by the run), once: before the run's lease ends, where the run
//!   ends it itself ([`HostShared::stop_book_of_unended_run`]), so that the next run on the instance is
//!   judged by rows that ended; else as its execution is left, whichever way that is.
//! - **A press no page confirmed** ([`RunBookCell::note_attempt`], [`RunBookCell::note_press`],
//!   [`RunBookCell::note_went_again`]): the attempts of the run's own steps, from which its end tells the
//!   keys whose changes it cannot count (`crate::resource_booking`, "Not confirmed").
//!
//! And what a run's end tells the memory of the proofs (`crate::book_proof`) says more: whether the
//! package has a select step, the catalog in force the end was judged by, and the keys a chain's head
//! handed on.
//!
//! Workflow #522 BOOK-B4b-4b (since 0.12.198; `contracts/resource-readings.md`, "Bookings", *A row that
//! stands for the runs before it*): that memory's reader. Where `scheduling.resource_book.spending` is on
//! beside the first switch (both off by default), an evaluation and the admission of its intents mark each
//! row that may stand for the runs before it, by the run that set it last, so that a run told its turns
//! before it asks for no reading of its own. **One function judges it**, `crate::book_covering`; what it
//! asks is gathered here, in the hold of the fact write gate the inputs were projected in
//! ([`HostShared::look_at_book_under_gate`]):
//!
//! - whether every run that goes on on the instance still has its lease, or its end is on the book
//!   already ([`HostShared::runs_hold_their_leases`]);
//! - the catalog in force, given by the caller, which holds the policy lock;
//! - since when the capacity the key regenerates up to has been what it is ([`capacity_since`]).
//!
//! What cannot be read marks nothing. A mark is in the instance's identity ([`given_book_identity`]), with
//! the run it names, so one given, or taken back, between an evaluation and an admission refuses that
//! instance's intent alone; with the second switch off nothing of this is looked at, and the inputs and
//! their identity are, byte for byte, those of the first alone. No view is given a mark.

use super::facts::FactPublicationPurpose;
use super::instance_activity::OutsideMove;
use super::*;
use crate::book_covering::{CoveringLook, covering_run};
use crate::book_proof::BookProofs;
use crate::codes::{ResourceBookCode, ResourceBookLocation};
use crate::policy_host::LoadedCatalog;
use crate::resource_booking::{
    BookBase, BookDrift, BookReading, BookRule, Compared, CountedTurns, KeyRegeneration, KeyTrail,
    ReadBack, RunBooking, RunPresses, RunProof, RunTrails, TrailRoot, always_one_turn,
    awaits_reading, book_run, catalog_book_changes, catalog_book_keys, chain_step, fact_capacity,
    key_regeneration, read_back_keys, row_state, stop_book,
};
use actingcommand_contract::{
    PoolBookState, PoolBookStop, PoolViewBook, RESOURCE_BOOK_DETECTOR, RESOURCE_BOOK_FACT_KEY,
    ResourceAdjustmentDeclaration, ResourceBook, ResourceBookDefect, ResourceBookEndReason,
    ResourceBookProblem, ResourceBookRow, ResourceBookState, ResourceBookWrite,
    ResourceBookingDeclaration, resource_book_snapshot_id,
};
use actingcommand_policy::{
    GivenBook, GivenBookState, GivenBooks, PoolBooked, chain_head_hands_on,
};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;

/// The record's `schema_version`; the book's own version is in its header row.
const RESOURCE_BOOK_RECORD_SCHEMA: &str = "fact.v1";

/// Workflow #285 R5: how the `source_snapshot_id` of the book a start ends begins
/// ([`HostShared::end_resource_books_on_start`]), which `reclaim-undo` tells it from every other write of a
/// book by.
pub(crate) const RESTART_SNAPSHOT_BEGINS: &str = "resource_book:restart:start-";

/// Workflow #522 BOOK-B4b-4a: what the subject of the write that ends the rows of a run without a
/// terminal says after the run (`resource_book:run_unbooked:<run>/no_terminal`).
const NO_TERMINAL: &str = "no_terminal";

/// The two resource book switches of an instance in effect (`HostShared::resource_book_context`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BookSwitches {
    /// Workflow #522 BOOK-B4a-3: `scheduling.resource_book.enabled`: the scheduler reads the book.
    pub(super) enabled: bool,
    /// Workflow #522 BOOK-B4b-4b: `scheduling.resource_book.spending`, off where `enabled` is: a row of it
    /// may stand for the runs before it.
    pub(super) spending: bool,
}

/// Workflow #522 BOOK-B4b-4b: what an evaluation or an admission asks its rows' marks by, beside the book
/// itself ([`HostShared::look_at_book_under_gate`]).
struct CoveringAsk<'a> {
    /// [`BookSwitches`]' `spending` of the instance.
    spending: bool,
    /// [`HostShared::runs_hold_their_leases`] of it; false, and not read, where `spending` is off.
    leases_held: bool,
    /// The catalog in force.
    catalog: Option<&'a LoadedCatalog>,
}

/// Workflow #522 BOOK-B4b-4b: what an evaluation is given of one key's row.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GivenKey {
    book: GivenBook,
    /// The run that set the row last, where the row stands for the runs before it ([`covering_run`]).
    covering: Option<String>,
}

/// Workflow #522 BOOK-B2: since when books are in use on this host: the instant the start found a
/// book in the store, a package that books was first prepared, or a book was first written; never
/// before. Until then nothing of a book is noted, read or written, and nothing that moves an
/// instance is noted for one; a row then opens only on a reading observed after that instant
/// (ruling 2: what moved before it was not noted).
#[derive(Debug, Default)]
pub(super) struct BookUse {
    since_unix_ms: AtomicU64,
    /// Workflow #522 BOOK-B4a-3: by instance alias, what of its book an evaluation does not take as
    /// it stands. In memory only: a start stops every row in force, which no longer needs it.
    doubts: Mutex<BTreeMap<String, BookDoubt>>,
    /// Workflow #522 BOOK-B4b-1: which packages' bookings a real reading has matched. In memory only.
    proofs: Mutex<BookProofs>,
    /// Workflow #522 BOOK-B4a-3, test only: how many times an evaluation's or an admission's inputs
    /// read an instance's book (never while its switch is off, but for the keys it was turned off
    /// on).
    #[cfg(test)]
    given_book_reads: AtomicUsize,
    /// Workflow #522 BOOK-B5-1, test only: how many times a view of the pools read an instance's
    /// book, counted apart from the evaluation's reads.
    #[cfg(test)]
    viewed_book_reads: AtomicUsize,
    /// Workflow #522 BOOK-B4a-3, test only: the next write of a book is refused, as a store that
    /// does not take it refuses it.
    #[cfg(test)]
    write_refused: AtomicBool,
    /// Workflow #522 BOOK-B4a-3, test only: how many failed writes were noted against their rows with
    /// the fact write gate free: an evaluation could have read those rows as they stood first.
    #[cfg(test)]
    late_doubts: AtomicUsize,
    /// Workflow #522 BOOK-B3, test only: how many times the comparison of readings read an
    /// instance's book (the coordinator's rulings of 12-20 on B3, ruling 30: never while books are
    /// not in use).
    #[cfg(test)]
    reconciliation_book_reads: AtomicUsize,
    /// Workflow #522 BOOK-B3, test only: how many keys the comparison of readings read a record or
    /// a rule of (the coordinator's rulings of 12-20 on B3, ruling 20: none where no row is in
    /// force).
    #[cfg(test)]
    reconciliation_reads: AtomicUsize,
    /// Workflow #522 BOOK-B3, test only: the next read of the rules of a run's readings fails, as
    /// a catalog that cannot be read does.
    #[cfg(test)]
    rules_refused: AtomicBool,
}

impl BookUse {
    /// The instant books came into use; `None` while they are not.
    pub(super) fn since(&self) -> Option<u64> {
        match self.since_unix_ms.load(Ordering::Acquire) {
            0 => None,
            at_unix_ms => Some(at_unix_ms),
        }
    }

    /// Books are in use from `at_unix_ms` on, unless they already are.
    fn begin(&self, at_unix_ms: u64) {
        let _ = self.since_unix_ms.compare_exchange(
            0,
            at_unix_ms.max(1),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// Workflow #522 BOOK-B3: the comparison of readings read a key's record or rule (counted in
    /// tests only).
    fn note_reconciliation_read(&self) {
        #[cfg(test)]
        self.reconciliation_reads.fetch_add(1, Ordering::AcqRel);
    }

    /// Workflow #522 BOOK-B3: the comparison of readings read an instance's book (counted in tests
    /// only).
    fn note_reconciliation_book_read(&self) {
        #[cfg(test)]
        self.reconciliation_book_reads
            .fetch_add(1, Ordering::AcqRel);
    }

    /// Workflow #522 BOOK-B3, test only: the failure of a read of the rules a test asked for.
    #[cfg(test)]
    fn refused_rules_for_test(&self) -> RuntimeHostResult<()> {
        if self.rules_refused.swap(false, Ordering::AcqRel) {
            return Err(RuntimeHostError::request(
                crate::codes::test_spellings::TestCode::BookRulesUnreadForTest,
                crate::codes::test_spellings::TestLocation::RefuseBookRulesForTest,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        Ok(())
    }
}

/// Workflow #522 BOOK-B4a-3 (the coordinator's rulings of 12-26; `contracts/instance-fact-store.md`,
/// "Resource book facts"): what of one instance's book an evaluation does not take as it stands.
/// Each part says that a key's record may hold more than there is; a key leaves it once a newer real
/// reading of it is in the store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct BookDoubt {
    /// A write of the book, or a part of one, failed then (`resource_book_unwritten`): a row still in
    /// force may be one that write would have stopped or booked on. Every row based on a reading
    /// observed by then counts as stopped. Workflow #522 BOOK-B4b-4a: or a run ended then, the instance's
    /// switch off, whose end leaves its rows in force only so that the book is written as it was
    /// ([`HostShared::doubt_rows_until_now`]).
    unwritten_unix_ms: Option<u64>,
    /// The book itself could not be read (`resource_book_record_unreadable`): which keys it had
    /// booked is not known.
    lost: Option<LostBook>,
    /// The instance's switch was turned off then: every row that had booked on a reading observed by
    /// then keeps its key unknown. `None` once each such key was read, and while the switch is on.
    switched_off_unix_ms: Option<u64>,
}

/// Workflow #522 BOOK-B4a-3: a stored book the format could not read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LostBook {
    /// When it was written. The first path that meets it replaces it (ruling 14), so whatever it had
    /// booked is on readings observed by then.
    written_unix_ms: u64,
    /// The keys a real reading observed after it was seen of: known again, by whatever writes them
    /// from then on.
    read: BTreeSet<String>,
}

impl LostBook {
    /// What is noted of a stored book written at `written_unix_ms` that could not be read, `noted`
    /// what was before: met again, it keeps the keys read since.
    fn met(noted: Option<Self>, written_unix_ms: u64) -> Self {
        noted
            .filter(|lost| lost.written_unix_ms >= written_unix_ms)
            .unwrap_or(Self {
                written_unix_ms,
                read: BTreeSet::new(),
            })
    }
}

/// Workflow #522 BOOK-B5-1: what one key's book says at one look
/// ([`HostShared::look_at_book_under_gate`]).
#[derive(Debug, Clone)]
struct BookedKey {
    /// What an evaluation is given of it.
    given: GivenBook,
    /// Workflow #522 BOOK-B4b-4b: [`GivenKey`]'s `covering`; `None` in every look of a view.
    covering: Option<String>,
    /// The real reading its row rests on and the runs booked since; `None` for a key of a book that
    /// could not be read.
    base: Option<BookedBase>,
    /// Why it is stopped, when it is: its row's own end before anything else
    /// ([`PoolBookStop`]).
    stopped_by: Option<PoolBookStop>,
}

/// Workflow #522 BOOK-B5-1: when the reading a row opened on was observed, and the runs it booked.
#[derive(Debug, Clone, Copy)]
struct BookedBase {
    observed_at_unix_ms: u64,
    runs: u32,
}

/// Workflow #522 BOOK-B5-1: what one look at an instance's book found, and what an evaluation that
/// took it notes after ([`HostShared::given_rows_under_gate`]).
#[derive(Debug)]
struct BookLook {
    /// By fact key, each key the book changes anything of.
    keys: BTreeMap<String, BookedKey>,
    /// What is left to note of a book that could not be read, `None` once each of its keys was read.
    lost: Option<LostBook>,
    /// The instance's switch is off and each key booked before it was turned off was read since.
    settled: bool,
}

/// Workflow #522 BOOK-B5-1: an instance's book as a view of its pools reads it
/// ([`HostShared::viewed_book_under_gate`]).
#[derive(Debug)]
pub(super) struct ViewedBook {
    /// `scheduling.resource_book.enabled` of the instance.
    pub(super) in_use: bool,
    keys: BTreeMap<String, BookedKey>,
}

impl ViewedBook {
    /// The books an evaluation of the instance `alias` would be given by this look.
    pub(super) fn given(&self, alias: &str) -> GivenBooks {
        let mut books = GivenBooks::default();
        for (fact_key, key) in &self.keys {
            books.give(alias, fact_key, key.given);
        }
        books
    }

    /// What stands beside the reading of a pool of `fact_key`, `booked` what the evaluator reads of
    /// the key ([`actingcommand_policy::pool_view_books`]): its amount and when it was set, with the
    /// row's base, its runs and why it stopped. A row given in force that the evaluator takes as
    /// stopped is one past a pool's constant capacity, its one rule that stops a row.
    pub(super) fn beside(&self, fact_key: &str, booked: PoolBooked) -> Option<PoolViewBook> {
        let key = self.keys.get(fact_key)?;
        let book = |state, as_of_unix_ms| PoolViewBook {
            state,
            current: None,
            unconfirmed_gain: false,
            base_observed_at_unix_ms: key.base.map(|base| base.observed_at_unix_ms),
            as_of_unix_ms,
            runs: key.base.map(|base| base.runs),
            stopped_by: None,
        };
        Some(match booked {
            PoolBooked::InForce {
                current,
                unconfirmed_gain,
                as_of_unix_ms,
            } => PoolViewBook {
                current: Some(current),
                unconfirmed_gain,
                ..book(PoolBookState::InForce, as_of_unix_ms)
            },
            PoolBooked::Stopped { as_of_unix_ms } => PoolViewBook {
                stopped_by: Some(key.stopped_by.unwrap_or(PoolBookStop::PastCapacity)),
                ..book(PoolBookState::Stopped, as_of_unix_ms)
            },
        })
    }
}

/// Workflow #522 BOOK-B5-1: the word of a row that ended by itself; `None` for one that did not end.
fn ended_by(row: &ResourceBookRow) -> Option<PoolBookStop> {
    row.end
        .as_ref()
        .filter(|_| row.state == ResourceBookState::Ended)
        .and_then(|end| PoolBookStop::of_end(end.reason))
}

impl BookUse {
    /// `change` made to what is noted of the instance `alias`, and what it then is. A thread that
    /// ended while it held the notes left them whole: each change is one assignment.
    fn doubt<T>(&self, alias: &str, change: impl FnOnce(&mut BookDoubt) -> T) -> T {
        let mut doubts = self
            .doubts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let noted = doubts.entry(alias.to_owned()).or_default();
        let answer = change(noted);
        if *noted == BookDoubt::default() {
            doubts.remove(alias);
        }
        answer
    }

    /// Workflow #522 BOOK-B5-1: what is noted of the instance `alias` now; nothing is changed.
    fn noted(&self, alias: &str) -> BookDoubt {
        self.doubts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(alias)
            .cloned()
            .unwrap_or_default()
    }

    /// Workflow #522 BOOK-B4b-1: notes what the end of a run on the instance `alias`, of the package
    /// content `content`, found and booked ([`BookProofs::note`]), `refused` when the store refused
    /// its write. A thread that ended while it held the notes may have left a drift half taken back:
    /// nothing is proved then until it is proved again.
    fn note_proof(&self, alias: &str, content: Option<&str>, proof: &RunProof, refused: bool) {
        if proof.is_empty() {
            return;
        }
        self.whole_proofs().note(alias, content, proof, refused);
    }

    /// Workflow #522 BOOK-B4b-4b: another catalog was put in force ([`BookProofs::catalog_changed`]),
    /// noted in the hold of the policy lock it was, so that no evaluation or admission by the new one
    /// marks a row of before it.
    pub(super) fn note_catalog_changed(&self) {
        self.whole_proofs().catalog_changed();
    }

    /// The proofs to note something in, none of them where a thread ended while it held them.
    fn whole_proofs(&self) -> std::sync::MutexGuard<'_, BookProofs> {
        self.proofs.lock().unwrap_or_else(|poisoned| {
            self.proofs.clear_poison();
            let mut proofs = poisoned.into_inner();
            *proofs = BookProofs::default();
            proofs
        })
    }

    /// A write of the instance `alias`'s book failed at `at_unix_ms`.
    fn note_unwritten(&self, alias: &str, at_unix_ms: u64) {
        self.doubt(alias, |noted| {
            noted.unwritten_unix_ms = noted.unwritten_unix_ms.max(Some(at_unix_ms));
        });
    }

    /// The instance `alias`'s stored book, written at `written_unix_ms`, could not be read. Met
    /// again, it keeps the keys read since.
    fn note_lost(&self, alias: &str, written_unix_ms: u64) {
        self.doubt(alias, |noted| {
            noted.lost = Some(LostBook::met(noted.lost.take(), written_unix_ms));
        });
    }

    /// The instance `alias`'s switch was turned on or off (`on`) at `at_unix_ms`. Turned off, its
    /// record of a key booked meanwhile says more than there is, so turning it off is not only not
    /// looking at the book; turned on, its rows say it again.
    pub(super) fn note_switched(&self, alias: &str, on: bool, at_unix_ms: u64) {
        self.doubt(alias, |noted| {
            noted.switched_off_unix_ms = (!on).then_some(at_unix_ms);
        });
    }

    /// An evaluation's or an admission's inputs read an instance's book (counted in tests only).
    fn note_given_book_read(&self) {
        #[cfg(test)]
        self.given_book_reads.fetch_add(1, Ordering::AcqRel);
    }

    /// Workflow #522 BOOK-B5-1: a view of the pools read an instance's book (counted in tests only).
    fn note_viewed_book_read(&self) {
        #[cfg(test)]
        self.viewed_book_reads.fetch_add(1, Ordering::AcqRel);
    }

    /// Workflow #522 BOOK-B4a-3, test only: the refusal of a book's write a test asked for.
    #[cfg(test)]
    fn refused_write_for_test(&self) -> RuntimeHostResult<()> {
        if self.write_refused.swap(false, Ordering::AcqRel) {
            return Err(RuntimeHostError::request(
                crate::codes::test_spellings::TestCode::BookWriteRefusedForTest,
                crate::codes::test_spellings::TestLocation::RefuseBookWriteForTest,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        Ok(())
    }
}

/// Workflow #522 BOOK-B4a-3: the identity of what each instance's book gives an evaluation, by
/// instance alias: every instance whose books are in use, a row given or not. Empty while none is.
pub(super) type GivenBookIdentities = BTreeMap<String, String>;

/// What a run's package says of its book, noted once before it executes.
#[derive(Debug, Clone)]
struct BookPackage {
    /// The run's registered instance alias, the book's scope.
    alias: String,
    /// Workflow #522 BOOK-B4b-4a: the run's identifier's text; `None` when it has none.
    run: Option<String>,
    /// Workflow #522 BOOK-B4b-1: its content, as its preparation measured it; `None` when it did not.
    content: Option<String>,
    /// Workflow #522 BOOK-B4b-4a: it has a select step (`PreparedContainedTask::chooses`).
    chooses: bool,
    bookings: Vec<ResourceBookingDeclaration>,
    /// Workflow #522 BOOK-B4b-4a: its adjustments by the amount shown.
    amounts: Vec<ResourceAdjustmentDeclaration>,
    /// Workflow #522 BOOK-B4b-1: what of the run's turns its bookings count.
    turns: CountedTurns,
    /// Workflow #522 BOOK-B4b, the chain's head: each of its runs is one turn, told so or not
    /// ([`always_one_turn`]).
    always_one_turn: bool,
    /// The keys its adjustments change.
    adjusts: BTreeSet<String>,
}

/// Workflow #522 BOOK-B4b-1: the catalog task a run is a dispatch of, noted at the dispatch.
#[derive(Debug, Clone)]
struct DispatchedTask {
    task_id: String,
    /// The keys the task may change ([`catalog_book_keys`]) by the catalog the dispatch was judged
    /// by; `None` when that catalog could not be read, which was told then.
    keys: Option<BTreeSet<String>>,
    /// Workflow #522 BOOK-B4b, the chain's head: that catalog's hash, `None` with `keys`.
    catalog_hash: Option<String>,
}

/// Workflow #522 BOOK-RB: the keys a run's package leaves to its own later reading, noted at its
/// dispatch.
#[derive(Debug)]
struct ReadBackKeys {
    /// By each operation that changes any of them ([`read_back_keys`]).
    changes: BTreeMap<String, BTreeSet<String>>,
    /// Those of the package's operations that record no effect: one counts as pressed from the start of
    /// its step, since what it stands for came at some moment after.
    without_effect: BTreeSet<String>,
}

impl ReadBackKeys {
    /// Whether an operation of the package leaves `fact_key` so.
    fn leave(&self, fact_key: &str) -> bool {
        self.changes.values().any(|keys| keys.contains(fact_key))
    }
}

/// Workflow #522 BOOK-B2: what a run's control notes for its end's book as the run goes
/// (`ContainedRunControl`), in memory only. Set once each but the confirmations, which only a
/// package that books counts, and (BOOK-RB) the presses and readings of the keys a package leaves to
/// its own later reading; nothing fails to be noted.
#[derive(Debug, Default)]
pub(super) struct RunBookCell {
    package: OnceLock<BookPackage>,
    /// Ruling 12: the catalog task the run is a dispatch of, noted while books are in use, and for a
    /// run whose package books.
    dispatched: OnceLock<DispatchedTask>,
    confirmations: Mutex<Vec<(u64, String)>>,
    /// The review's 4(c): why the first confirmation that could not be counted was not.
    uncounted: OnceLock<Outcome>,
    /// Workflow #522 BOOK-RB: set for a run the policy dispatched whose package leaves a key to its own
    /// later reading, where the instance's switch was on; the two below stay empty without it.
    read_back: OnceLock<ReadBackKeys>,
    /// By key, where its presses and readings stand.
    read_back_noted: Mutex<BTreeMap<String, ReadBack>>,
    /// Workflow #522 BOOK-B4b-4a: the attempts of the run's own steps, of a package that books a key or
    /// adjusts one by the amount shown; empty for any other.
    presses: Mutex<RunPresses>,
    /// Workflow #522 BOOK-B4b-4a: set once the run has its terminal, beside which its book was written, or
    /// once its end without one was seen to.
    ended: OnceLock<()>,
    /// Workflow #522 BOOK-B4b-4b: set once the book says what the run's end does to it: written beside the
    /// run's terminal, or, for an end without one, its rows ended or doubted. `ended` is set before that is
    /// done, to do it once.
    on_the_book: OnceLock<()>,
}

impl RunBookCell {
    /// A cell that has noted nothing, which a run's control starts with (a constant function, as
    /// the control's own constructor is one).
    pub(super) const fn new() -> Self {
        Self {
            package: OnceLock::new(),
            dispatched: OnceLock::new(),
            confirmations: Mutex::new(Vec::new()),
            uncounted: OnceLock::new(),
            read_back: OnceLock::new(),
            read_back_noted: Mutex::new(BTreeMap::new()),
            presses: Mutex::new(RunPresses::new()),
            ended: OnceLock::new(),
            on_the_book: OnceLock::new(),
        }
    }

    /// Workflow #522 BOOK-B4b-4a: notes that an attempt of the run's own step `step_index`, of the
    /// operation `operation_id`, started (no layer's: a layer books nothing).
    pub(super) fn note_attempt(&self, step_index: u32, operation_id: &str) {
        let Some(package) = self.counting_package() else {
            return;
        };
        let told = package
            .bookings
            .iter()
            .any(|booking| booking.operation_id() == Some(operation_id))
            || package
                .amounts
                .iter()
                .any(|adjustment| adjustment.operation_id == operation_id);
        self.presses().start(step_index, operation_id, told);
    }

    /// Workflow #522 BOOK-B4b-4a: notes that the attempt that goes on, of the operation `operation_id`, was
    /// confirmed, as an adjustment of it is told.
    pub(super) fn note_adjusted(&self, operation_id: &str) {
        self.presses().confirm(operation_id);
    }

    /// Workflow #522 BOOK-B4b-4a: notes that the run's own attempt that goes on pressed: an effect of it
    /// completed, the last frame before it captured at `after_unix_ms` (0 when none was, or its instant is
    /// no Unix time).
    pub(super) fn note_press(&self, after_unix_ms: u64) {
        if self.counting_package().is_some() {
            self.presses().press(after_unix_ms);
        }
    }

    /// Workflow #522 BOOK-B4b-4a: notes that a round of the run's `again` did not take.
    pub(super) fn note_went_again(&self) {
        if self.counting_package().is_some() {
            self.presses().go_again();
        }
    }

    /// The run's package when what it presses is counted: it books a key, or adjusts one by the amount
    /// shown.
    fn counting_package(&self) -> Option<&BookPackage> {
        self.package
            .get()
            .filter(|package| !package.bookings.is_empty() || !package.amounts.is_empty())
    }

    fn presses(&self) -> std::sync::MutexGuard<'_, RunPresses> {
        self.presses
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Workflow #522 BOOK-B4b-4a: notes that the run has its terminal, beside which its book was written.
    fn note_terminal(&self) {
        let _ = self.ended.set(());
        self.note_on_the_book();
    }

    /// Workflow #522 BOOK-B4b-4b: notes that the instance's book says what the run's end does to it.
    fn note_on_the_book(&self) {
        let _ = self.on_the_book.set(());
    }

    /// Workflow #522 BOOK-B4b-4b: whether [`Self::note_on_the_book`] was noted.
    pub(super) fn is_on_the_book(&self) -> bool {
        self.on_the_book.get().is_some()
    }

    /// Workflow #522 BOOK-B4b-4a: the instance's alias and the run's identifier's text (`None` when it has
    /// none), for a run that noted a package and has no terminal: answered once.
    pub(super) fn end_without_terminal(&self) -> Option<(String, Option<String>)> {
        let package = self.package.get()?;
        self.ended.set(()).ok()?;
        Some((package.alias.clone(), package.run.clone()))
    }

    /// Workflow #522 BOOK-RB: notes that an effect of the operation `operation_id` completed (an input or
    /// an application's), `handed_over` frames handed to recognition before it, whether it is ever
    /// confirmed or not. Only an operation that changes a key the package leaves to its own later
    /// reading is noted; a layer's of the same name counts too, which can only keep a row from opening.
    pub(super) fn note_effect(&self, operation_id: &str, handed_over: usize) {
        let Some(keys) = self
            .read_back
            .get()
            .and_then(|left| left.changes.get(operation_id))
        else {
            return;
        };
        let mut noted = self.read_back_noted();
        for fact_key in keys {
            noted
                .entry(fact_key.clone())
                .or_default()
                .press(handed_over);
        }
    }

    /// Workflow #522 BOOK-RB: notes that a step of the operation `operation_id` started, `handed_over`
    /// frames handed over before it: as [`Self::note_effect`] for one that records no effect, nothing
    /// for any other.
    pub(super) fn note_step_started(&self, operation_id: &str, handed_over: usize) {
        if self
            .read_back
            .get()
            .is_some_and(|left| left.without_effect.contains(operation_id))
        {
            self.note_effect(operation_id, handed_over);
        }
    }

    /// Workflow #522 BOOK-RB: notes that the frame at `place` among those the run handed over, captured
    /// at `observed_at_unix_ms`, gave a reading of `fact_key`, if the package leaves that key to it.
    pub(super) fn note_own_reading(&self, fact_key: &str, place: usize, observed_at_unix_ms: u64) {
        if self
            .read_back
            .get()
            .is_some_and(|left| left.leave(fact_key))
        {
            self.read_back_noted()
                .entry(fact_key.to_owned())
                .or_default()
                .read(place, observed_at_unix_ms);
        }
    }

    fn read_back_noted(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, ReadBack>> {
        self.read_back_noted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes one confirmation of the operation `operation_id`, which a booking counts, at its
    /// frame's capture instant in Unix ms. Workflow #522 BOOK-B4b-4a: the attempt it ends was confirmed.
    pub(super) fn note_confirmation(&self, at_unix_ms: u64, operation_id: &str) {
        self.presses().confirm(operation_id);
        self.confirmations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((at_unix_ms, operation_id.to_owned()));
    }

    /// Notes that a confirmation could not be counted (`why`): the run's own bookings book
    /// nothing and their rows stop.
    pub(super) fn note_uncounted(&self, why: Outcome) {
        let _ = self.uncounted.set(why);
    }

    /// What the run noted, taken once by its terminal; `None` when it noted no package. `at_entry`
    /// says the run failed at its entry, `any_key` that it is no dispatch of a catalog task.
    pub(super) fn take(&self, at_entry: bool, any_key: bool) -> Option<RunBookNotes> {
        let package = self.package.get()?.clone();
        let unconfirmed = self
            .presses()
            .uncounted_keys(&package.bookings, &package.amounts);
        let confirmations = std::mem::take(
            &mut *self
                .confirmations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        Some(RunBookNotes {
            alias: package.alias,
            content: package.content,
            always_one_turn: package.always_one_turn,
            dispatched: self.dispatched.get().cloned(),
            uncounted: self.uncounted.get().cloned(),
            booking: RunBooking {
                at_entry,
                bookings: package.bookings,
                confirmations,
                uncounted: self.uncounted.get().is_some(),
                turns: package.turns,
                unconfirmed,
                chooses: package.chooses,
                adjusts: package.adjusts,
                any_key,
                read_back: std::mem::take(&mut *self.read_back_noted()),
                ..RunBooking::default()
            },
            reads_back: false,
            doubts_rows: false,
        })
    }
}

/// What a run noted for its end's book, as its terminal takes it.
#[derive(Debug, Clone)]
pub(super) struct RunBookNotes {
    alias: String,
    content: Option<String>,
    /// [`BookPackage`]'s `always_one_turn`.
    always_one_turn: bool,
    dispatched: Option<DispatchedTask>,
    uncounted: Option<Outcome>,
    booking: RunBooking,
    /// Workflow #522 BOOK-RB: the run read a key back ([`RunBooking::reads_any_back`]), judged with what
    /// it published, before its terminal says how it ended (nor whether `busy`).
    reads_back: bool,
    /// Workflow #522 BOOK-B4b-4a: it went on from a press no page confirmed with the instance's switch
    /// off: its end is written as without that, and the rows it leaves are doubted.
    doubts_rows: bool,
}

/// How the readings of one run's end are compared ([`HostShared::book_rules`]), read in one hold of
/// the policy lock: each key's rule (Workflow #522 BOOK-B3; BOOK-B4b-2: and that of each key the run
/// books or adjusts which regenerates), and (BOOK-B4a-1) when a timeline reset last cleared it by its
/// reading's frame, for a key one did.
#[derive(Debug, Default)]
struct ReadingRules {
    rules: BTreeMap<String, BookRule>,
    resets: BTreeMap<String, u64>,
    /// Workflow #522 BOOK-B4b-4a: the hash of the catalog in force they were read from; `None` while none
    /// is.
    catalog_hash: Option<String>,
}

/// Workflow #522 BOOK-B4b-4a: held while a run executes, from when it noted its package on: however its
/// execution is left (every return, one written later included, and a panic), a run whose main package
/// had started and which has no terminal then ends every row in force of its instance
/// ([`HostShared::stop_book_without_terminal`]).
#[must_use]
pub(super) struct BookUntilTerminal<'a> {
    host: &'a HostShared,
    control: Arc<ContainedRunControl>,
}

impl<'a> BookUntilTerminal<'a> {
    pub(super) const fn of(host: &'a HostShared, control: Arc<ContainedRunControl>) -> Self {
        Self { host, control }
    }
}

impl Drop for BookUntilTerminal<'_> {
    fn drop(&mut self) {
        self.host.stop_book_without_terminal(&self.control);
    }
}

/// What one edit of a book reads beside the book: each key's active record, and whether the
/// stored record could not be read (no row opens then).
pub(super) struct BookRead {
    pub(super) bases: BTreeMap<String, BookBase>,
    pub(super) unreadable: bool,
}

/// What one edit wrote: its write's word and subject (`resource_book:<write>:<subject>`; no word,
/// no publication), and the keys the host warns of beside it.
pub(super) struct BookEdit {
    pub(super) write: Option<ResourceBookWrite>,
    pub(super) subject: String,
    pub(super) underflows: Vec<(String, u32)>,
    pub(super) unwritten: Vec<String>,
    /// Workflow #522 BOOK-B3: the readings of the run that did not match their rows.
    pub(super) drifts: Vec<BookDrift>,
}

/// Workflow #515, since 0.12.205: a reading of a run that matched its key's row, as
/// `resource_book_matched` tells it. Nothing of how much either held, nor how wide a range was, is kept.
struct BookMatch {
    fact_key: String,
    /// The first run that booked on the row; `None` while none did.
    first_run: Option<String>,
    /// One value alone would have matched, and the reading was it: the width of [`Compared::Matched`] is
    /// 0. That width counts what a full key held back, so it is not 0 of one, close as its bounds lie.
    exact: bool,
}

/// What one write of a book met, recorded once the gate is released
/// ([`HostShared::record_book_notes`]).
pub(super) struct BookNotes {
    alias: String,
    /// Where: a run's end, a stop outside a run, the Runtime's write itself.
    operation: ResourceBookLocation,
    unreadable: Option<ResourceBookDefect>,
    /// A failure of the write short of the store's own fatal latch: a refusal, a lock, the clock.
    refused: Option<RuntimeHostError>,
    underflows: Vec<(String, u32)>,
    unwritten: Vec<String>,
    /// Why a confirmation of the run could not be counted.
    uncounted: Option<Outcome>,
    /// Workflow #522 BOOK-B3: the readings of the run that did not match their rows, and the run's
    /// links their warnings are recorded under ([`Self::on_run`]).
    drifts: Vec<BookDrift>,
    /// Workflow #515, since 0.12.205: the readings of the run that matched their rows, told under the
    /// same links.
    matches: Vec<BookMatch>,
    links: Option<EventLinksDraft>,
    /// Workflow #522 BOOK-B4a-3: what failed is already noted against the instance's rows
    /// ([`HostShared::doubt_book`]).
    doubted: bool,
}

impl BookNotes {
    fn new(alias: &str, operation: ResourceBookLocation) -> Self {
        Self {
            alias: alias.to_owned(),
            operation,
            unreadable: None,
            refused: None,
            underflows: Vec::new(),
            unwritten: Vec::new(),
            uncounted: None,
            drifts: Vec::new(),
            matches: Vec::new(),
            links: None,
            doubted: false,
        }
    }

    /// Whether anything of what it notes is a `resource_book_unwritten`.
    fn left_unwritten(&self) -> bool {
        self.refused.is_some() || !self.unwritten.is_empty() || self.uncounted.is_some()
    }

    fn failed(alias: &str, operation: ResourceBookLocation, error: RuntimeHostError) -> Self {
        Self {
            refused: Some(error),
            ..Self::new(alias, operation)
        }
    }

    /// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 23): the notes of
    /// the run whose records carry `links`: a reading of it that did not match, and (Workflow #515) one
    /// that did, is told under them, with the run's other records.
    pub(super) fn on_run(mut self, links: &EventLinksDraft) -> Self {
        if !self.drifts.is_empty() || !self.matches.is_empty() {
            self.links = Some(links.clone());
        }
        self
    }
}

/// The canonical text of a typed identifier (`evt_<hex>`, `run_<hex>`, `req_<hex>`).
pub(super) fn book_identifier_text(identifier: &impl serde::Serialize) -> Option<String> {
    serde_json::to_value(identifier)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
}

/// The failure of an identifier with no text where a book's write needs it.
fn identifier_untold(operation: ResourceBookLocation) -> RuntimeHostError {
    RuntimeHostError::request(
        SharedCode::RuntimeIdentifierIssueFailed,
        operation,
        RuntimeErrorCode::InvalidRequest,
    )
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
                ResourceBookLocation::Write,
                &BTreeSet::new(),
                (write, subject),
                |_| true,
                |book, _, _| {
                    edit(book);
                    Some(BookEdit {
                        write: Some(write),
                        subject: subject.to_owned(),
                        underflows: Vec::new(),
                        unwritten: Vec::new(),
                        drifts: Vec::new(),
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
                    self.record_resource_book_unreadable(alias, defect);
                }
                match notes.refused {
                    Some(error) => Err(error),
                    None => Ok(()),
                }
            }
        }
    }

    /// Workflow #522 BOOK-B2: the edit of the instance `alias`'s book under the fact write gate the
    /// caller holds: the store synchronized and the book's record read (an unreadable one is no
    /// book, noted); when `may_change` answers that the edit can change the book read, the active
    /// record of each of `keys` and of each key the book holds read ([`BookBase`]), the Runtime
    /// clock sampled once and `edit` applied at it; and, when the edit names a write, the whole
    /// book published from its snapshot, observed at max(that instant, the previous record's
    /// observation + 1). An edit that cannot change anything reads no key, samples no clock and
    /// writes nothing. The coordinator's rulings of 12-20, the second fix round's ruling 14: a
    /// stored record the format cannot read is replaced whatever `may_change` answers, by the book
    /// the edit leaves (an empty one when it changes nothing), published from `replace` (its
    /// write's word and subject) when the edit names no write, so the next path reads a book and
    /// tells nothing. What it met is answered for [`Self::record_book_notes`]: a refusal of the
    /// store short of fatal is noted; any other failure is returned for the caller to note.
    pub(super) fn edit_resource_book_under_gate(
        &self,
        alias: &str,
        operation: ResourceBookLocation,
        keys: &BTreeSet<String>,
        replace: (ResourceBookWrite, &str),
        may_change: impl FnOnce(&ResourceBook) -> bool,
        edit: impl FnOnce(&mut ResourceBook, &BookRead, u64) -> Option<BookEdit>,
    ) -> RuntimeHostResult<BookNotes> {
        let scope = FactScope::Instance {
            instance_id: alias.to_owned(),
        };
        self.synchronize_fact_store_under_gate()?;
        let mut notes = BookNotes::new(alias, operation);
        let (previous, mut book, bases) = {
            let facts = lock(&self.facts, ResourceBookLocation::Write)?;
            let previous = facts
                .active_revision(&scope, RESOURCE_BOOK_FACT_KEY)
                .map(|(record, _, _)| (record.content.clone(), record.observed_at_unix_ms));
            let book = match &previous {
                None => ResourceBook::default(),
                Some((content, written_unix_ms)) => ResourceBook::read_content(content, alias)
                    .unwrap_or_else(|defect| {
                        notes.unreadable = Some(defect);
                        // Workflow #522 BOOK-B4a-3: in this hold of the gate, before the book this
                        // edit writes in its place could be read as one that booked nothing.
                        self.book_use.note_lost(alias, *written_unix_ms);
                        ResourceBook::default()
                    }),
            };
            // The second fix round's ruling 14: an unreadable record is replaced by the first path
            // that meets it.
            if notes.unreadable.is_none() && !may_change(&book) {
                return Ok(notes);
            }
            let bases = keys
                .iter()
                .cloned()
                .chain(book.rows().map(|(fact_key, _)| fact_key.to_owned()))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter_map(|fact_key| {
                    let base = book_base(&facts, &scope, &fact_key)?;
                    Some((fact_key, base))
                })
                .collect::<BTreeMap<_, _>>();
            (previous, book, bases)
        };
        let read = BookRead {
            bases,
            unreadable: notes.unreadable.is_some(),
        };
        let now_unix_ms = self.clock.sample()?.unix_ms;
        let (write, subject) = match edit(&mut book, &read, now_unix_ms) {
            Some(edited) => {
                notes.underflows = edited.underflows;
                notes.unwritten = edited.unwritten;
                notes.drifts = edited.drifts;
                match edited.write {
                    Some(write) => (write, edited.subject),
                    None if read.unreadable => (replace.0, replace.1.to_owned()),
                    None => return Ok(notes),
                }
            }
            None if read.unreadable => (replace.0, replace.1.to_owned()),
            None => return Ok(notes),
        };
        #[cfg(test)]
        if let Err(error) = self.book_use.refused_write_for_test() {
            notes.refused = Some(error);
            return Ok(notes);
        }
        let observed_at_unix_ms = previous.map_or(now_unix_ms, |(_, observed_at_unix_ms)| {
            now_unix_ms.max(observed_at_unix_ms.saturating_add(1))
        });
        let record = resource_book_record(
            alias,
            book.value(alias),
            resource_book_snapshot_id(write, &subject),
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
            Ok(_) => self.book_use.begin(observed_at_unix_ms),
            Err(error) if error.is_fatal() => return Err(error),
            Err(error) => notes.refused = Some(error),
        }
        Ok(notes)
    }

    /// Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b): notes on `cell`, as a
    /// scheduled run is dispatched, the catalog task it is a dispatch of (`context`) and the keys that
    /// task may change on its instance by the catalog the dispatch was judged by, read under the
    /// policy lock, which its caller does not hold. A catalog that cannot be read is told, and the
    /// run's end then stops every row of a key it does not book. Nothing fails here.
    pub(super) fn note_book_dispatch(&self, cell: &RunBookCell, context: &PolicyRunContext) {
        let task_id = context.catalog_task_id();
        let alias = context.instance_alias();
        let read = self.policy().and_then(|policy| {
            let catalog = lock(policy, ResourceBookLocation::BookRun)?
                .dispatched_catalog(context, ResourceBookLocation::BookRun)?;
            Ok((
                catalog_book_keys(catalog.compiled(), task_id, alias),
                catalog.generation().catalog_hash().to_owned(),
            ))
        });
        let (keys, catalog_hash) = match read {
            Ok((keys, catalog_hash)) => (Some(keys), Some(catalog_hash)),
            Err(error) => {
                self.record_book_notes(BookNotes::failed(
                    alias,
                    ResourceBookLocation::BookRun,
                    error,
                ));
                (None, None)
            }
        };
        let _ = cell.dispatched.set(DispatchedTask {
            task_id: task_id.to_owned(),
            keys,
            catalog_hash,
        });
    }

    /// Workflow #522 BOOK-RB (the coordinator's rulings of 12-27 on B4b, supplement I): notes on `cell`,
    /// as a scheduled run on the instance `alias` is dispatched, the keys its package leaves to its own
    /// later reading ([`read_back_keys`]), and answers whether there is any: only where the instance's
    /// `scheduling.resource_book.enabled` is on, read once here and only for a package that leaves one.
    /// Off, or not readable (told once), nothing is noted: the run's end is as without the rule, whatever
    /// is switched while it goes on.
    pub(super) fn note_read_back_keys(
        &self,
        cell: &RunBookCell,
        alias: &str,
        prepared: &actingcommand_execution_kernel::PreparedContainedTask,
    ) -> bool {
        let changes = read_back_keys(
            prepared.resource_adjustments(),
            prepared.resource_bookings(),
            !prepared.external_steps().is_empty(),
        );
        if changes.is_empty() {
            return false;
        }
        match self.resource_book_context(&[alias], ResourceBookLocation::BookRun) {
            Ok(switches) if switches.get(alias).is_some_and(|switches| switches.enabled) => {
                let _ = cell.read_back.set(ReadBackKeys {
                    changes,
                    without_effect: prepared.operations_without_effect().into_iter().collect(),
                });
                true
            }
            Ok(_) => false,
            Err(error) => {
                self.record_book_notes(BookNotes::failed(
                    alias,
                    ResourceBookLocation::BookRun,
                    error,
                ));
                false
            }
        }
    }

    /// Workflow #522 BOOK-B2: notes, before the run executes, what its package says of its book
    /// (its instance alias, its bookings, the keys its adjustments change) on its control's
    /// cell. A package that books brings books into use, and so (BOOK-RB) does one that leaves a key to
    /// its own later reading ([`Self::note_read_back_keys`]); a package that books nothing notes
    /// nothing while they are not in use. Workflow #522 BOOK-B4b-1: with its content as its
    /// preparation measured it, and what of the turns the run makes its bookings count, `one_turn`
    /// whether a policy dispatch told it to make one. Workflow #522 BOOK-B4b, the chain's head: and
    /// whether each of its runs is one turn, whatever it is told. Workflow #522 BOOK-B4b-4a: with the run
    /// `run_id` it is, its adjustments by the amount shown and whether it has a select step. Nothing fails
    /// here.
    pub(super) fn note_book_package(
        &self,
        control: &ContainedRunControl,
        alias: &str,
        run_id: &impl serde::Serialize,
        prepared: &actingcommand_execution_kernel::PreparedContainedTask,
        one_turn: bool,
    ) {
        let bookings = prepared.resource_bookings();
        let uses_books = !bookings.is_empty() || control.run_book().read_back.get().is_some();
        if !uses_books && self.book_use.since().is_none() {
            return;
        }
        if uses_books && self.book_use.since().is_none() {
            // The coordinator's rulings of 12-20, the second fix round's ruling 15: a clock that
            // cannot be read is told (`resource_book_unwritten` caused by it) and books stay out of
            // use, so this run books nothing; the next preparation of a package that books tries
            // again.
            match self.clock.sample() {
                Ok(sample) => self.book_use.begin(sample.unix_ms),
                Err(error) => self.record_book_notes(BookNotes::failed(
                    alias,
                    ResourceBookLocation::BookRun,
                    error,
                )),
            }
        }
        let turns = prepared.turns();
        let _ = control.run_book().package.set(BookPackage {
            alias: alias.to_owned(),
            run: book_identifier_text(run_id),
            content: control
                .package_load()
                .and_then(|load| load.content_hash.clone()),
            chooses: prepared.chooses(),
            bookings: bookings.to_vec(),
            amounts: prepared
                .resource_adjustments()
                .iter()
                .filter(|adjustment| adjustment.amount.is_some())
                .cloned()
                .collect(),
            turns: CountedTurns::of(&turns, one_turn),
            always_one_turn: always_one_turn(&turns),
            adjusts: prepared.adjustment_keys().into_iter().collect(),
        });
    }

    /// Workflow #522 BOOK-B2: what the run of the request `request_id` on the instance
    /// `instance_id` books at its end, read before its terminal takes the fact write gate:
    /// nothing while books are not in use or for a run that noted nothing; with `trails`, the
    /// records its end published. A run whose package books nothing reads whether its instance
    /// holds a book and stops there when it holds none, but for the move of the coordinator's
    /// rulings of 12-20, ruling 19 ([`Self::note_unbooked_run_end`]). Ruling 12: a dispatch's
    /// catalog task's keys;
    /// rulings 2 and 6: for a run that books, the instants after which a reading may open a row.
    /// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 22): for the readings
    /// to compare, if any, how each is compared ([`Self::book_rules`]); a catalog or a clock that
    /// cannot be read compares none of them. Workflow #522 BOOK-B4b, the chain's head: with the keys the
    /// run only hands on to the steps after it ([`Self::handed_on_keys`]); a run that hands one on goes
    /// on as one that books does, on an instance that holds no book too, since it may open a row.
    /// Workflow #522 BOOK-B4b-2: and how each key the run books or adjusts regenerates, with when the
    /// run began; what cannot be read books no regeneration. A key it only hands on needs no such rule:
    /// nothing is booked on its row. Workflow #522 BOOK-RB: a run whose own last reading of a key came
    /// after everything it did to it ([`RunBooking::reads_back`]) goes on as one that books does, on an
    /// instance that holds no book too. Workflow #522 BOOK-B4b-4a: a run that went on from a press no page
    /// confirmed stops the rows of the keys it may have changed only where the instance's switch is on,
    /// read here and for such a run alone; off, its end is written as without that and its rows are
    /// doubted ([`Self::book_run_under_gate`]). And the catalog in force its end is judged by is noted.
    /// Nothing fails here: what could not be read is told once and books nothing.
    pub(super) fn run_book_before_gate(
        &self,
        request_id: RequestId,
        instance_id: InstanceId,
        trails: RunTrails,
    ) -> Option<RunBookNotes> {
        let since_unix_ms = self.book_use.since()?;
        let control = match lock(&self.contained_runs, ResourceBookLocation::BookRun) {
            Ok(runs) => runs.get(&request_id).cloned()?,
            Err(error) => {
                // No alias to name: the instance's identifier stands for it.
                let instance = book_identifier_text(&instance_id).unwrap_or_default();
                self.record_book_notes(BookNotes::failed(
                    &instance,
                    ResourceBookLocation::BookRun,
                    error,
                ));
                return None;
            }
        };
        let mut notes = control.take_run_book()?;
        let alias = notes.alias.clone();
        let failed = |error: RuntimeHostError| {
            self.record_book_notes(BookNotes::failed(
                &alias,
                ResourceBookLocation::BookRun,
                error,
            ));
        };
        match self.handed_on_keys(&notes) {
            Ok(keys) => notes.booking.hands_on = keys,
            Err(error) => failed(error),
        }
        notes.reads_back = notes.booking.reads_any_back(&trails.keys);
        if notes.booking.bookings.is_empty()
            && notes.booking.hands_on.is_empty()
            && !notes.reads_back
        {
            let holds = lock(&self.facts, ResourceBookLocation::BookRun).map(|facts| {
                facts
                    .active_record(
                        &FactScope::Instance {
                            instance_id: alias.clone(),
                        },
                        RESOURCE_BOOK_FACT_KEY,
                    )
                    .is_some()
            });
            match holds {
                Ok(true) => {}
                Ok(false) => {
                    // The coordinator's rulings of 12-20, ruling 19: no book is made for a run
                    // that books nothing; a reading of its own it may have changed after is
                    // kept from opening a row by a move at its end.
                    self.note_unbooked_run_end(&notes, &trails.keys, instance_id);
                    return None;
                }
                Err(error) => {
                    failed(error);
                    return None;
                }
            }
        }
        if !notes.booking.unconfirmed.is_empty() {
            match self.scheduler_reads_book(&alias, ResourceBookLocation::BookRun) {
                Ok(true) => {}
                Ok(false) => {
                    notes.booking.unconfirmed.clear();
                    notes.doubts_rows = true;
                }
                Err(error) => failed(error),
            }
        }
        // Workflow #522 BOOK-B4b-4a: a key is handed on by the very catalog the dispatch was judged by.
        let handed_on_by = notes
            .dispatched
            .as_ref()
            .filter(|_| !notes.booking.hands_on.is_empty())
            .and_then(|dispatched| dispatched.catalog_hash.clone());
        // Workflow #522 BOOK-B4b-2: a run that books or adjusts a key books what it regenerated too.
        let changes_keys = !notes.booking.bookings.is_empty() || !notes.booking.adjusts.is_empty();
        if !trails.readings.is_empty() || changes_keys {
            match self.book_rules(&alias, &trails.readings, &notes.booking) {
                Ok(read) => {
                    notes.booking.rules = read.rules;
                    notes.booking.resets = read.resets;
                    // Another catalog since the keys were handed on: no one of the two judged it all.
                    notes.booking.catalog_hash = read.catalog_hash.filter(|judged_by| {
                        handed_on_by
                            .as_ref()
                            .is_none_or(|handed_on_by| handed_on_by == judged_by)
                    });
                }
                Err(error) => failed(error),
            }
        } else {
            notes.booking.catalog_hash = handed_on_by;
        }
        match self.book_resets(&alias, &notes.booking) {
            Ok(cleared) => notes.booking.cleared = cleared,
            Err(error) => failed(error),
        }
        notes.booking.trails = trails.keys;
        notes.booking.readings = trails.readings;
        if let Some(dispatched) = &notes.dispatched {
            match self.run_catalog_keys(dispatched, &alias) {
                Ok(Some(keys)) => notes.booking.catalog = keys,
                // The catalog's keys unread: the run stops every row of a key it does not book.
                Ok(None) => notes.booking.any_key = true,
                Err(error) => {
                    notes.booking.any_key = true;
                    failed(error);
                }
            }
        }
        // A run that hands a key on may open its row, so it needs the instants a reading opens one after.
        if changes_keys || !notes.booking.hands_on.is_empty() {
            let start_unix_ms = self.instance_facts_loaded_at_unix_ms.max(since_unix_ms);
            let quiet = self.instance_activities.quiet_of(instance_id, request_id);
            if let Ok(Some(quiet)) = &quiet {
                notes.booking.began_unix_ms = quiet.began_unix_ms;
            }
            let taken_over = lock(&self.scheduling_pause, ResourceBookLocation::BookRun)
                .map(|table| table.holds_instance(&alias));
            let (quiet_since_unix_ms, own_quiet_since_unix_ms) = match (quiet, taken_over) {
                (Ok(Some(quiet)), Ok(taken_over)) => (
                    if taken_over {
                        u64::MAX
                    } else {
                        start_unix_ms
                            .max(quiet.before_unix_ms)
                            .max(quiet.during_unix_ms)
                    },
                    start_unix_ms.max(quiet.during_unix_ms),
                ),
                // The run's own begin is not on the table: no reading opens a row.
                (Ok(None), Ok(_)) => (u64::MAX, u64::MAX),
                (Err(error), _) | (_, Err(error)) => {
                    failed(error);
                    (u64::MAX, u64::MAX)
                }
            };
            notes.booking.quiet_since_unix_ms = quiet_since_unix_ms;
            notes.booking.own_quiet_since_unix_ms = own_quiet_since_unix_ms;
        }
        Some(notes)
    }

    /// Ruling 12 of the rulings table: the keys of the instance `alias`'s pools the catalog task
    /// `dispatched` consumes or produces: by the catalog its dispatch was judged by (Workflow #522
    /// BOOK-B4b-1), and by the active one, read under the policy lock, which adds none when it does not
    /// hold the task. `None` when the first could not be read at the dispatch, which was told then.
    fn run_catalog_keys(
        &self,
        dispatched: &DispatchedTask,
        alias: &str,
    ) -> RuntimeHostResult<Option<BTreeSet<String>>> {
        let Some(mut keys) = dispatched.keys.clone() else {
            return Ok(None);
        };
        let active = lock(self.policy()?, ResourceBookLocation::BookRun)?.active_loaded();
        if let Some(catalog) = active {
            keys.extend(catalog_book_keys(
                catalog.compiled(),
                &dispatched.task_id,
                alias,
            ));
        }
        Ok(Some(keys))
    }

    /// Workflow #522 BOOK-B4b, the chain's head (the coordinator's rulings of 12-26 on B4b, supplement F;
    /// `contracts/resource-readings.md`, "Bookings", *In a chain*): the keys the catalog task of the
    /// dispatch `notes` tells of changes, which its package neither books nor adjusts, and which it
    /// only hands on to the steps after it: it is the head of a chain whose every step that may change
    /// the key books it, and which, for each way its own catalog entry changes the key, comes to a step
    /// that books it that way whichever way the chain goes ([`chain_head_hands_on`]). What the step's
    /// package books is read from the policy host's table of the bound packages, in memory
    /// ([`chain_step`]). None for a package whose runs are not each one turn: it may take the key and
    /// not declare it (`contracts/resource-readings.md`, "Bookings", *Counting*). None where that cannot
    /// be told: a catalog that is no longer the one the dispatch was judged by, no table of it or one
    /// whose packages' files changed since, an instance the policy does not name (which steps run on it
    /// is not known then). Nothing but the notes is read for a run whose task changes no such key. What
    /// the run itself came to is judged at its terminal ([`Self::book_run_under_gate`]).
    fn handed_on_keys(&self, notes: &RunBookNotes) -> RuntimeHostResult<BTreeSet<String>> {
        let Some(dispatched) = notes.dispatched.as_ref().filter(|_| notes.always_one_turn) else {
            return Ok(BTreeSet::new());
        };
        let mut keys = dispatched.keys.clone().unwrap_or_default();
        keys.retain(|fact_key| {
            !notes.booking.adjusts.contains(fact_key)
                && notes
                    .booking
                    .bookings
                    .iter()
                    .all(|booking| booking.fact_key != *fact_key)
        });
        if keys.is_empty() {
            return Ok(keys);
        }
        let (catalog, booked) = {
            let policy = lock(self.policy()?, ResourceBookLocation::BookRun)?;
            (policy.active_loaded(), policy.task_booked_keys())
        };
        let (Some(catalog), Some(booked)) = (catalog, booked) else {
            return Ok(BTreeSet::new());
        };
        if dispatched.catalog_hash.as_deref() != Some(catalog.generation().catalog_hash()) {
            return Ok(BTreeSet::new());
        }
        let (alias, compiled) = (notes.alias.as_str(), catalog.compiled());
        let instance = self.book_instance(alias)?;
        if instance.game_id.is_empty() {
            return Ok(BTreeSet::new());
        }
        // The catalog `keys` were read from: it names each of them at least one way.
        let changes = catalog_book_changes(compiled, &dispatched.task_id, alias);
        keys.retain(|fact_key| {
            changes
                .iter()
                .filter(|(changed, _)| changed == fact_key)
                .all(|(_, direction)| {
                    chain_head_hands_on(compiled, &instance, &dispatched.task_id, |step| {
                        chain_step(
                            compiled,
                            &step.id,
                            alias,
                            (fact_key.as_str(), *direction),
                            booked.get(&step.id).map(Vec::as_slice),
                        )
                    })
                })
        });
        Ok(keys)
    }

    /// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 20): of `keys`,
    /// those a successful run is about to publish readings of on the instance `alias`, each key
    /// whose row is in force on the instance's book, with the event of the key's record now (its
    /// text), which the run's first record of the key replaces. Read once, before the run's first
    /// record is published: the book's record, and nothing more where it holds no row in force of
    /// those keys. A book the format cannot read compares nothing (the run's end tells it), and a
    /// store that cannot be read is told and compares nothing. Nothing fails here.
    pub(super) fn book_reconciliation_bases(
        &self,
        alias: &str,
        keys: &BTreeSet<String>,
    ) -> BTreeMap<String, String> {
        if keys.is_empty() {
            return BTreeMap::new();
        }
        let facts = match lock(&self.facts, ResourceBookLocation::BookRun) {
            Ok(facts) => facts,
            Err(error) => {
                self.record_book_notes(BookNotes::failed(
                    alias,
                    ResourceBookLocation::BookRun,
                    error,
                ));
                return BTreeMap::new();
            }
        };
        let scope = FactScope::Instance {
            instance_id: alias.to_owned(),
        };
        self.book_use.note_reconciliation_book_read();
        let Some(Ok(book)) = facts
            .active_record(&scope, RESOURCE_BOOK_FACT_KEY)
            .map(|record| ResourceBook::read_content(&record.content, alias))
        else {
            return BTreeMap::new();
        };
        keys.iter()
            .filter(|fact_key| {
                book.row(fact_key)
                    .is_some_and(|row| row.state == ResourceBookState::InForce)
            })
            .filter_map(|fact_key| {
                self.book_use.note_reconciliation_read();
                let (_, _, event_id) = facts.active_revision(&scope, fact_key)?;
                Some((fact_key.clone(), book_identifier_text(&event_id)?))
            })
            .collect()
    }

    /// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 22): how the run's
    /// reading of each key of `readings` on the instance `alias` is compared, read from the catalog
    /// in force under the policy lock, before the fact write gate ([`key_regeneration`]): exactly
    /// where no pool that regenerates reads the key; in a range ([`BookRule::Regenerating`]) where
    /// one rule of regeneration does, its pools all of exactly the instance's scope, with the
    /// capacity an evaluation holds them to now (a number the catalog writes, or its capacity fact
    /// read as the evaluation reads it). A key that pools of different rules or of a wider scope
    /// regenerate, one whose capacity fact gives no capacity, and every key while no catalog is in
    /// force are left out: they are not compared. Workflow #522 BOOK-B4a-1 (the coordinator's rulings
    /// of 12-26, ruling 6): with each key's rule, when a timeline reset of that catalog last cleared
    /// the key on the instance, at or before the reading's frame, as an evaluation judges a reset
    /// (`actingcommand_policy::latest_fact_reset`, the instance's server and game those the policy
    /// names it by); the clock is read only for a key a reset of the catalog names. Workflow #522
    /// BOOK-B4b-2: with the same rule of each other key the run `booking` books or adjusts, where one
    /// regenerates it, for what its row books of that. A catalog or a clock that cannot be read fails
    /// the whole: nothing is compared, and the run books its changes alone.
    fn book_rules(
        &self,
        alias: &str,
        readings: &BTreeMap<String, BookReading>,
        booking: &RunBooking,
    ) -> RuntimeHostResult<ReadingRules> {
        #[cfg(test)]
        self.book_use.refused_rules_for_test()?;
        let instance = self.book_instance(alias)?;
        let policy = lock(self.policy()?, ResourceBookLocation::BookRun)?;
        let Some(catalog) = policy.active_loaded() else {
            return Ok(ReadingRules::default());
        };
        let pools = &catalog.compiled().catalog().pools.pools;
        let events = &catalog.compiled().catalog().timeline.events;
        let mut read = ReadingRules {
            catalog_hash: Some(catalog.generation().catalog_hash().to_owned()),
            ..ReadingRules::default()
        };
        let mut now = None;
        for (fact_key, reading) in readings {
            self.book_use.note_reconciliation_read();
            let rule = match key_regeneration(pools, alias, fact_key) {
                KeyRegeneration::Never => Some(BookRule::Exact),
                KeyRegeneration::By { pool, projection } => {
                    self.regeneration_rule(alias, pool, projection, &mut now)?
                }
                KeyRegeneration::Unknown => None,
            };
            let Some(rule) = rule else {
                continue;
            };
            if events.iter().any(|event| event.invalidates_key(fact_key)) {
                let at = time_at(self.book_time(&mut now)?, reading.observed_at_unix_ms);
                let reset = actingcommand_policy::latest_fact_reset(
                    catalog.compiled(),
                    &instance,
                    fact_key,
                    at,
                )?;
                if let Some(reset) = reset {
                    read.resets.insert(fact_key.clone(), reset);
                }
            }
            read.rules.insert(fact_key.clone(), rule);
        }
        let changed = booking
            .bookings
            .iter()
            .map(|booking| booking.fact_key.as_str())
            .chain(booking.adjusts.iter().map(String::as_str))
            .filter(|fact_key| !readings.contains_key(*fact_key))
            .collect::<BTreeSet<_>>();
        for fact_key in changed {
            if let KeyRegeneration::By { pool, projection } =
                key_regeneration(pools, alias, fact_key)
                && let Some(rule) = self.regeneration_rule(alias, pool, projection, &mut now)?
            {
                read.rules.insert(fact_key.to_owned(), rule);
            }
        }
        Ok(read)
    }

    /// Workflow #522 BOOK-B4a-3: when a timeline reset of the catalog in force last cleared, by now,
    /// each key of the instance `alias` the run `booking` books, adjusts or hands on, as an evaluation
    /// judges a reset ([`Self::book_rules`] judges those of its readings at their frames). The catalog
    /// is read only for a run that names such a key, and the instance and the clock only for a key a
    /// reset of it names.
    fn book_resets(
        &self,
        alias: &str,
        booking: &RunBooking,
    ) -> RuntimeHostResult<BTreeMap<String, u64>> {
        let keys = booking
            .bookings
            .iter()
            .map(|booking| booking.fact_key.as_str())
            .chain(booking.adjusts.iter().map(String::as_str))
            .chain(booking.hands_on.iter().map(String::as_str))
            .collect::<BTreeSet<_>>();
        if keys.is_empty() {
            return Ok(BTreeMap::new());
        }
        let active = lock(self.policy()?, ResourceBookLocation::BookRun)?.active_loaded();
        let Some(catalog) = active else {
            return Ok(BTreeMap::new());
        };
        let events = &catalog.compiled().catalog().timeline.events;
        let mut cleared = BTreeMap::new();
        for fact_key in keys {
            if !events.iter().any(|event| event.invalidates_key(fact_key)) {
                continue;
            }
            let reset = actingcommand_policy::latest_fact_reset(
                catalog.compiled(),
                &self.book_instance(alias)?,
                fact_key,
                self.book_time(&mut None)?,
            )?;
            if let Some(reset) = reset {
                cleared.insert(fact_key.to_owned(), reset);
            }
        }
        Ok(cleared)
    }

    /// The instance `alias` as a timeline reset's scope is judged on it: its server and game those
    /// the policy names it by.
    fn book_instance(&self, alias: &str) -> RuntimeHostResult<InstanceSnapshot> {
        let (server_id, game_id) = self.silence_identity(alias)?;
        Ok(InstanceSnapshot {
            instance_id: alias.to_owned(),
            server_id,
            game_id,
            host_id: String::new(),
            available: true,
            capability_operation_ids: Vec::new(),
            preferred_task_ids: Vec::new(),
        })
    }

    /// The Runtime clock's time one read of the rules judges at ([`Self::book_rules`]), sampled
    /// once, the first time it is needed.
    fn book_time(&self, now: &mut Option<EvaluationTime>) -> RuntimeHostResult<EvaluationTime> {
        if let Some(time) = *now {
            return Ok(time);
        }
        let sample = self.runtime_clock_sample()?;
        let time = EvaluationTime {
            unix_ms: sample.unix_ms,
            monotonic_ms: sample.monotonic_ms,
        };
        *now = Some(time);
        Ok(time)
    }

    /// Workflow #522 BOOK-B3 (ruling 22): the range rule of a key the pool `pool` of the instance
    /// `alias` regenerates by `projection`, with the capacity an evaluation holds the pool to at
    /// `now` (the Runtime clock, sampled once when a capacity is read from its fact) and, BOOK-B4b-2,
    /// since when that fact has held it. `None` for a projection of no period, and for a capacity fact
    /// that gives no capacity.
    fn regeneration_rule(
        &self,
        alias: &str,
        pool: &actingcommand_policy::PoolSpec,
        projection: &actingcommand_policy::RegenProjection,
        now: &mut Option<EvaluationTime>,
    ) -> RuntimeHostResult<Option<BookRule>> {
        let Some(per_ms) = std::num::NonZeroU64::new(projection.per_ms) else {
            return Ok(None);
        };
        let (capacity, capacity_since_unix_ms) = match &pool.capacity {
            actingcommand_policy::PoolCapacity::Constant(capacity) => (Some(*capacity), 0),
            actingcommand_policy::PoolCapacity::Fact(reference) => {
                let time = self.book_time(now)?;
                self.book_use.note_reconciliation_read();
                let held = lock(&self.facts, ResourceBookLocation::BookRun)?
                    .active_record_since(
                        &FactScope::Instance {
                            instance_id: alias.to_owned(),
                        },
                        &reference.fact_key,
                    )
                    .map(|(record, since_unix_ms)| (record.clone(), since_unix_ms));
                // The coordinator's rulings of 12-20 on B3, ruling 29: as an evaluation reads it,
                // through `actingcommand_policy::pool_capacity_with`.
                (
                    fact_capacity(pool, held.as_ref().map(|(record, _)| record), time),
                    held.as_ref().map_or(0, |(_, since_unix_ms)| *since_unix_ms),
                )
            }
        };
        Ok(capacity.map(|capacity| BookRule::Regenerating {
            amount: projection.amount,
            per_ms,
            capacity,
            capacity_since_unix_ms,
        }))
    }

    /// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 19): the end of a run
    /// whose package books nothing (`notes`), on the instance `instance_id` that holds no book,
    /// with the records its end published (`trails`). When the trail of a key starts on the run's
    /// own reading and the run may have changed the key after it (the second fix round's ruling
    /// 11's test: a run of no catalog task, an adjustment of the key, or the key of a pool its
    /// catalog task consumes or produces), the instance moved at the run's end, never before the
    /// latest such reading: no reading observed until then opens a row, and the next real reading
    /// opens one as before. No book is written. Any other run (a recognition maintenance package's,
    /// one that read nothing) notes nothing and reads no catalog. A catalog that cannot be read is
    /// told and counts every key the run read.
    fn note_unbooked_run_end(
        &self,
        notes: &RunBookNotes,
        trails: &BTreeMap<String, KeyTrail>,
        instance_id: InstanceId,
    ) {
        let read = trails
            .iter()
            .filter_map(|(fact_key, trail)| match trail.root {
                TrailRoot::Reading {
                    value: Some(_),
                    observed_at_unix_ms,
                } => Some((fact_key.as_str(), observed_at_unix_ms)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let booking = &notes.booking;
        let changed = |fact_key: &str| booking.any_key || booking.adjusts.contains(fact_key);
        let mut read_at_unix_ms = read
            .iter()
            .filter(|(fact_key, _)| changed(fact_key))
            .map(|(_, observed_at_unix_ms)| *observed_at_unix_ms)
            .max();
        let rest = read
            .iter()
            .filter(|(fact_key, _)| !changed(fact_key))
            .collect::<Vec<_>>();
        if !rest.is_empty()
            && let Some(dispatched) = &notes.dispatched
        {
            let keys = self
                .run_catalog_keys(dispatched, &notes.alias)
                .unwrap_or_else(|error| {
                    self.record_book_notes(BookNotes::failed(
                        &notes.alias,
                        ResourceBookLocation::BookRun,
                        error,
                    ));
                    None
                });
            let of_catalog = rest
                .iter()
                .filter(|(fact_key, _)| keys.as_ref().is_none_or(|keys| keys.contains(*fact_key)))
                .map(|(_, observed_at_unix_ms)| *observed_at_unix_ms)
                .max();
            read_at_unix_ms = read_at_unix_ms.max(of_catalog);
        }
        if let Some(read_at_unix_ms) = read_at_unix_ms {
            self.note_instance_moved(
                &notes.alias,
                instance_id,
                OutsideMove::UnbookedRunEnd { read_at_unix_ms },
            );
        }
    }

    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): the book of a run by
    /// what it noted (`notes`, [`Self::run_book_before_gate`]), under the fact write gate the
    /// caller holds, in the hold its terminal is committed in and before it. `run_id` is the run's,
    /// `succeeded_on` the outcome key its terminal selects when it succeeded. A run that failed at its
    /// entry, or that can change nothing of the book, writes nothing. Workflow #522 BOOK-B4b, the
    /// chain's head: `only_went` whether the run succeeded and completed no designated effect. One that
    /// did not hands no key on after all: the row of each such key stops, and the run's own reading of
    /// it is kept from opening one, on an instance that holds no book too, as for a run whose package
    /// books the key and that did not book it. BOOK-RB: `busy` whether that outcome is one the package
    /// marks so: such a run read no key back ([`RunBooking::busy`]). BOOK-B4b-4a: a run that went on from a
    /// press no page confirmed with the instance's switch off has its rows doubted in the same hold of the
    /// gate. What the write met is answered for [`Self::record_book_notes`]; nothing of it changes the
    /// terminal.
    pub(super) fn book_run_under_gate(
        &self,
        notes: Option<RunBookNotes>,
        run_id: &impl serde::Serialize,
        only_went: bool,
        succeeded_on: Option<&str>,
        busy: bool,
    ) -> Option<BookNotes> {
        let notes = notes?;
        let mut booking = notes.booking;
        if booking.at_entry {
            return None;
        }
        let Some(run) = book_identifier_text(run_id) else {
            return Some(BookNotes::failed(
                &notes.alias,
                ResourceBookLocation::BookRun,
                identifier_untold(ResourceBookLocation::BookRun),
            ));
        };
        booking.run = run;
        booking.outcome_key = succeeded_on.map(str::to_owned);
        booking.busy = busy;
        // Judged before the keys it does not hand on after all are taken back: such a run noted no move
        // of the instance (`note_unbooked_run_end`), so the book keeps its own reading of them from
        // opening a row. BOOK-RB: nor did one that read a key back, should it not have succeeded or have
        // ended `busy`.
        let may_open =
            !booking.bookings.is_empty() || !booking.hands_on.is_empty() || notes.reads_back;
        if !only_went {
            booking.hands_on.clear();
        }
        let keys = booking.read_keys();
        let mut proof = RunProof::default();
        let edited = self.edit_resource_book_under_gate(
            &notes.alias,
            ResourceBookLocation::BookRun,
            &keys,
            (
                ResourceBookWrite::Stopped(ResourceBookEndReason::RunUnbooked),
                booking.run.as_str(),
            ),
            |book| may_open || !book.is_empty(),
            |book, read, now_unix_ms| {
                let plan = book_run(book, &booking, &read.bases, now_unix_ms, read.unreadable);
                proof = plan.proof;
                plan.write.map(|write| BookEdit {
                    write: write.write,
                    subject: booking.run.clone(),
                    underflows: write.underflows,
                    unwritten: write.unwritten,
                    drifts: write.drifts,
                })
            },
        );
        let mut edited = edited.unwrap_or_else(|error| {
            BookNotes::failed(&notes.alias, ResourceBookLocation::BookRun, error)
        });
        edited.uncounted = notes.uncounted;
        // Workflow #515, since 0.12.205: the readings of the run that matched their rows, whatever became
        // of the write, which came after the comparison. The instance's switch is not asked.
        edited.matches = proof
            .compared
            .iter()
            .filter_map(|(fact_key, row)| match row.found {
                Compared::Matched { width, .. } => Some(BookMatch {
                    fact_key: fact_key.clone(),
                    first_run: row.first_run.clone(),
                    exact: width == 0,
                }),
                Compared::Drifted => None,
            })
            .collect();
        // Workflow #522 BOOK-B4b-1: what the run found and booked, in the same hold of the gate.
        self.book_use.note_proof(
            &notes.alias,
            notes.content.as_deref(),
            &proof,
            edited.refused.is_some(),
        );
        // Workflow #522 BOOK-B4a-3: before the gate is released, so that no evaluation reads the
        // rows this write left as they were.
        self.doubt_book(&mut edited);
        if notes.doubts_rows {
            self.doubt_rows_until_now(&notes.alias);
        }
        Some(edited)
    }

    /// Workflow #522 BOOK-B2 (rulings 7 and 8): stops the instance `alias`'s book outside a run,
    /// in its own hold of the fact write gate: each row in force ends with `reason` (by `by`, a
    /// request's identifier's text). The write's subject is `subject`, which names it alone.
    /// BOOK-B4b-4a: and at the end of a run without a terminal, by that run.
    /// Nothing to stop writes nothing, and (the coordinator's rulings of 12-20, the second fix
    /// round's ruling 16) a book that holds no row in force reads no key. Nothing fails here: what
    /// went wrong is told once.
    pub(super) fn stop_resource_book(
        &self,
        alias: &str,
        reason: ResourceBookEndReason,
        by: Option<&str>,
        subject: &str,
    ) {
        let failed = |error| BookNotes::failed(alias, ResourceBookLocation::Stop, error);
        let notes = match lock(&self.fact_write_gate, ResourceBookLocation::Stop) {
            Err(error) => failed(error),
            Ok(_gate) => {
                let mut notes = self
                    .edit_resource_book_under_gate(
                        alias,
                        ResourceBookLocation::Stop,
                        &BTreeSet::new(),
                        (ResourceBookWrite::Stopped(reason), subject),
                        |book| {
                            book.rows()
                                .any(|(_, row)| row.state == ResourceBookState::InForce)
                        },
                        |book, _, _| {
                            let (changed, unwritten) = stop_book(book, reason, by);
                            (changed || !unwritten.is_empty()).then(|| BookEdit {
                                write: changed.then_some(ResourceBookWrite::Stopped(reason)),
                                subject: subject.to_owned(),
                                underflows: Vec::new(),
                                unwritten,
                                drifts: Vec::new(),
                            })
                        },
                    )
                    .unwrap_or_else(failed);
                // Workflow #522 BOOK-B4a-3: before the gate is released, as at a run's end.
                self.doubt_book(&mut notes);
                notes
            }
        };
        self.record_book_notes(notes);
    }

    /// Workflow #522 BOOK-B4a-3 (the coordinator's rulings of 12-26): what a write of a book could
    /// not write (every `resource_book_unwritten`) noted against the instance's rows, once: a row
    /// that should have stopped, or booked, may still be in force as it was, so an evaluation that
    /// reads the book takes every row based on a reading observed by now as stopped, until the key is
    /// read again. Noted whether the instance's switch is on or off, since it may be turned on. A
    /// clock that cannot be read notes the end of time: no row counts until the next start.
    fn doubt_book(&self, notes: &mut BookNotes) {
        if notes.doubted || !notes.left_unwritten() {
            return;
        }
        notes.doubted = true;
        #[cfg(test)]
        if self.fact_write_gate.try_lock().is_ok() {
            self.book_use.late_doubts.fetch_add(1, Ordering::AcqRel);
        }
        self.doubt_rows_until_now(&notes.alias);
    }

    /// Every row of the instance `alias` based on a reading observed by now counts as stopped from here
    /// on, whatever the store holds of it ([`Self::doubt_book`]); in memory alone, nothing is written.
    fn doubt_rows_until_now(&self, alias: &str) {
        let at_unix_ms = match self.clock.sample() {
            Ok(sample) => sample.unix_ms,
            Err(error) => {
                self.fatal.report_warning(&error.outcome());
                u64::MAX
            }
        };
        self.book_use.note_unwritten(alias, at_unix_ms);
    }

    /// Workflow #522 BOOK-B4b-4a: whether the scheduler reads the book of the instance `alias`: its
    /// `scheduling.resource_book.enabled` in effect now.
    fn scheduler_reads_book(
        &self,
        alias: &str,
        operation: ResourceBookLocation,
    ) -> RuntimeHostResult<bool> {
        let switches = self.resource_book_context(&[alias], operation)?;
        Ok(switches.get(alias).is_some_and(|switches| switches.enabled))
    }

    /// Workflow #522 BOOK-B4b-4a: notes that the run of the request `request_id` has its terminal, beside
    /// which its book was written, so that nothing more of it ends its instance's rows. Read only while
    /// books are in use. A registry that cannot be read leaves the run as one without a terminal: its rows
    /// end, and the paths after this one tell the failure.
    pub(super) fn note_run_terminal(&self, request_id: RequestId) {
        if self.book_use.since().is_none() {
            return;
        }
        if let Ok(runs) = lock(&self.contained_runs, ResourceBookLocation::BookRun)
            && let Some(control) = runs.get(&request_id)
        {
            control.run_book().note_terminal();
        }
    }

    /// Workflow #522 BOOK-B4b-4a: [`Self::stop_book_without_terminal`] of the run of the request
    /// `request_id`, called before its lease ends, so that the rows it leaves have ended when the next run
    /// on the instance is judged. A run no registry names, and a registry that cannot be read, leave it to
    /// the run's own exit ([`BookUntilTerminal`]).
    pub(super) fn stop_book_of_unended_run(&self, request_id: RequestId) {
        if self.book_use.since().is_none() {
            return;
        }
        let control = match lock(&self.contained_runs, ResourceBookLocation::Stop) {
            Ok(runs) => runs.get(&request_id).cloned(),
            Err(_) => None,
        };
        if let Some(control) = control {
            self.stop_book_without_terminal(&control);
        }
    }

    /// Workflow #522 BOOK-B4b-4a: the end of the run of `control` without a terminal, once its main package
    /// had started ([`ContainedRunControl::end_book_without_terminal`]): what it did to its instance's keys
    /// is in no booking, so every row in force of the instance ends (`run_unbooked`, by the run). Where the
    /// instance's switch is off nothing is written and its rows are doubted, in one hold of the fact write
    /// gate with the read of the switch, so that no evaluation that finds the switch turned on reads them
    /// before. Unwinding from a panic writes nothing either: the rows are doubted. Seen to once for a run;
    /// nothing for one that has its terminal. Nothing fails here: what went wrong is told once, and doubts
    /// the rows. Workflow #522 BOOK-B4b-4b: until that is done, a run whose lease is gone marks no row of the
    /// instance ([`Self::runs_hold_their_leases`]).
    fn stop_book_without_terminal(&self, control: &ContainedRunControl) {
        let Some((alias, run)) = control.end_book_without_terminal() else {
            return;
        };
        if thread::panicking() {
            self.doubt_rows_until_now(&alias);
            control.run_book().note_on_the_book();
            return;
        }
        let operation = ResourceBookLocation::Stop;
        let read = lock(&self.fact_write_gate, operation).and_then(|_gate| {
            let read = self.scheduler_reads_book(&alias, operation)?;
            if !read {
                self.doubt_rows_until_now(&alias);
            }
            Ok(read)
        });
        match (read, run) {
            // The run's end may have written the book already, by the same reason, before its terminal
            // was refused: the store takes one snapshot id for one record alone, so this write names
            // its own.
            (Ok(true), Some(run)) => {
                self.stop_resource_book(
                    &alias,
                    ResourceBookEndReason::RunUnbooked,
                    Some(&run),
                    &format!("{run}/{NO_TERMINAL}"),
                );
            }
            (Ok(true), None) => self.record_book_notes(BookNotes::failed(
                &alias,
                operation,
                identifier_untold(operation),
            )),
            (Ok(false), _) => {}
            (Err(error), _) => {
                self.record_book_notes(BookNotes::failed(&alias, operation, error));
            }
        }
        control.run_book().note_on_the_book();
    }

    /// Workflow #522 BOOK-B4b-4b: whether every run that goes on on the instance `alias` still has its
    /// lease, or its end is on the instance's book already. A lease goes while its run executes when it is
    /// swept past the run's bound, released or handed on: what that run did to the instance's keys is on no
    /// row yet, only the run's own end says it (every row in force ends), and meanwhile another run may
    /// book on them. `false` too where it cannot be told: an instance not registered, or a table that
    /// cannot be read, a failure the evaluation's own reads of those tables tell.
    fn runs_hold_their_leases(&self, alias: &str) -> bool {
        let operation = HostLocation::ProjectPolicyFacts;
        let instance_id = lock(&self.registered_instances, operation)
            .ok()
            .and_then(|instances| {
                instances
                    .iter()
                    .find(|(_, instance)| instance.instance_alias == alias)
                    .map(|(instance_id, _)| *instance_id)
            });
        let Some(instance_id) = instance_id else {
            return false;
        };
        let leases = lock(&self.contained_runs, operation).map(|runs| {
            runs.values()
                .filter(|control| control.instance_id == instance_id)
                .filter_map(|control| control.lease_off_the_book())
                .collect::<Vec<_>>()
        });
        let Ok(leases) = leases else {
            return false;
        };
        leases.is_empty()
            || lock(&self.scheduler, operation).is_ok_and(|scheduler| {
                let held = scheduler.active_tokens();
                leases
                    .iter()
                    .all(|lease_id| held.iter().any(|token| token.lease_id() == *lease_id))
            })
    }

    /// Workflow #522 BOOK-B4a-3 (the coordinator's rulings of 12-26; `contracts/instance-fact-store.md`,
    /// "Projection into the evaluation"): gives the inputs of an evaluation or an admission at
    /// `now_unix_ms` (`facts` and `readings`, projected in the caller's hold of the fact write gate)
    /// the resource books of the instances whose `scheduling.resource_book.enabled` is on, and puts
    /// them into the inputs' identity. Answers each such instance's own identity, which its intents'
    /// view holds (`dispatch_view_identity`). Workflow #522 BOOK-B4b-4b: where
    /// `scheduling.resource_book.spending` is on too, with each row that stands for the runs before it
    /// marked so ([`covering_run`]), by the catalog in force `catalog`, which the caller reads: it holds
    /// the policy lock.
    ///
    /// **With every switch off nothing changes.** An instance whose switch is off is passed over
    /// before anything of its book is read; where that leaves none, `facts` and `readings` are not
    /// touched, so the evaluation reads the inputs, and hashes the bytes, it did before there were
    /// books, whatever the books hold. The one exception is an instance just turned off: its record
    /// of a key says nothing of what was booked on it, and the spending gates would let that be spent
    /// twice, so each such key stays unknown until it is read once; the first inputs that find none
    /// left forget it, and from then on it is passed over as any other.
    ///
    /// Only the evaluation and the admission are given the books here. Every other reader of the
    /// policy's inputs (the goals' views, the input identity of a position, the forward projection, the
    /// strategy report) reads the records, and so does the view of the pools, which when it is asked
    /// says beside them what the book says ([`Self::viewed_book_under_gate`]).
    pub(super) fn give_resource_books_under_gate(
        &self,
        facts: &mut EvaluationFacts,
        readings: &mut actingcommand_policy::GivenPoolReadings,
        now_unix_ms: u64,
        catalog: Option<&LoadedCatalog>,
    ) -> RuntimeHostResult<GivenBookIdentities> {
        let aliases = facts
            .instances
            .iter()
            .map(|instance| instance.instance_id.as_str())
            .collect::<Vec<_>>();
        let switches = self.resource_book_context(&aliases, HostLocation::ProjectPolicyFacts)?;
        let mut books = GivenBooks::default();
        let mut identities = GivenBookIdentities::new();
        for (alias, switches) in switches {
            let rows = self.given_rows_under_gate(&alias, switches, now_unix_ms, catalog)?;
            let Some(rows) = rows else {
                continue;
            };
            books.use_on(&alias);
            for (fact_key, row) in &rows {
                match &row.covering {
                    Some(last_run) => books.give_covering(&alias, fact_key, row.book, last_run),
                    None => books.give(&alias, fact_key, row.book),
                }
            }
            identities.insert(alias, given_book_identity(&rows)?);
        }
        if !identities.is_empty() {
            readings.give_books(books);
            facts.fact_snapshot_id =
                crate::fact_store::snapshot_id_with_books(&facts.fact_snapshot_id, &identities)?;
        }
        Ok(identities)
    }

    /// What the book of the instance `alias` gives the inputs at `now_unix_ms`, by key
    /// ([`row_state`], and BOOK-B4b-4b [`covering_run`] by the catalog in force `catalog`), its switches
    /// `switches`; `None` where its book is not in use, which reads nothing of it. A stored book the
    /// format cannot read gives no row and fails nothing, on this
    /// instance or another: each key it may have booked is unknown until it is read again
    /// ([`LostBook`]), and the next path that writes the book tells it (ruling 14). Workflow #522
    /// BOOK-B5-1: the evaluation's own way to [`Self::look_at_book_under_gate`], the one that notes what
    /// the look settled: what is left of a book that could not be read, and the switch forgotten once
    /// every key booked before it was turned off was read since.
    fn given_rows_under_gate(
        &self,
        alias: &str,
        switches: BookSwitches,
        now_unix_ms: u64,
        catalog: Option<&LoadedCatalog>,
    ) -> RuntimeHostResult<Option<BTreeMap<String, GivenKey>>> {
        let BookSwitches { enabled, spending } = switches;
        let asked = CoveringAsk {
            spending,
            leases_held: spending && self.runs_hold_their_leases(alias),
            catalog,
        };
        let Some(BookLook {
            keys,
            lost,
            settled,
        }) = self.look_at_book_under_gate(alias, enabled, now_unix_ms, Some(&asked))?
        else {
            return Ok(None);
        };
        self.book_use.note_given_book_read();
        self.book_use.doubt(alias, |noted| {
            noted.lost = lost;
            if settled {
                noted.switched_off_unix_ms = None;
            }
        });
        if settled {
            return Ok(None);
        }
        let given = |key: BookedKey| GivenKey {
            book: key.given,
            covering: key.covering,
        };
        Ok(Some(
            keys.into_iter()
                .map(|(fact_key, key)| (fact_key, given(key)))
                .collect(),
        ))
    }

    /// Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5, A): the book of the instance
    /// `alias` as a view of its pools at `now_unix_ms` reads it, in the hold of the fact write gate its
    /// facts were projected in: whether the scheduler reads it, and what an evaluation now would be
    /// given of it. It goes through [`Self::look_at_book_under_gate`] alone and notes nothing: whatever
    /// a view finds, the next evaluation reads what it would have read without the view. With the
    /// switch off and nothing booked before it left to read, no book is read.
    pub(super) fn viewed_book_under_gate(
        &self,
        alias: &str,
        now_unix_ms: u64,
    ) -> RuntimeHostResult<ViewedBook> {
        let in_use = self
            .resource_book_context(&[alias], HostLocation::PoolView)?
            .get(alias)
            .is_some_and(|switches| switches.enabled);
        let look = self.look_at_book_under_gate(alias, in_use, now_unix_ms, None)?;
        if look.is_some() {
            self.book_use.note_viewed_book_read();
        }
        Ok(ViewedBook {
            in_use,
            keys: look.map(|look| look.keys).unwrap_or_default(),
        })
    }

    /// Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5, A): one look at the book of
    /// the instance `alias` at `now_unix_ms`, its switch `on` or not: what each key's row gives
    /// ([`row_state`]), why it is stopped when it is, and what the look settles for an evaluation to
    /// note ([`BookLook`]). `None` where its book is not in use, which reads nothing of it. **It
    /// changes nothing**, neither the notes on the book ([`BookDoubt`]) nor the store: what is noted is
    /// read once ([`BookUse::noted`]) and what a look finds is only answered. A view of the pools
    /// reads the book through it directly. Workflow #522 BOOK-B4b-4b: with `asked`, an evaluation's or an
    /// admission's, and `scheduling.resource_book.spending` on, each key's row is judged once as one that
    /// may stand for the runs before it ([`covering_run`]); and while a run of the instance goes on without
    /// its lease, a row in force of no run yet, which the head of a chain opened, waits for a reading: that
    /// run may be the step that takes the key.
    fn look_at_book_under_gate(
        &self,
        alias: &str,
        on: bool,
        now_unix_ms: u64,
        asked: Option<&CoveringAsk<'_>>,
    ) -> RuntimeHostResult<Option<BookLook>> {
        let asked = asked.filter(|asked| asked.spending);
        let doubt = self.book_use.noted(alias);
        if !on && doubt.switched_off_unix_ms.is_none() {
            return Ok(None);
        }
        // Since when the rows are not to be taken as they stand, and the word for one that is not.
        let (since, not_taken) = if on {
            (doubt.unwritten_unix_ms, PoolBookStop::BookUnwritten)
        } else {
            (doubt.switched_off_unix_ms, PoolBookStop::SwitchedOff)
        };
        let scope = FactScope::Instance {
            instance_id: alias.to_owned(),
        };
        let facts = lock(&self.facts, HostLocation::ProjectPolicyFacts)?;
        let mut lost = doubt.lost;
        let book = match facts
            .active_record(&scope, RESOURCE_BOOK_FACT_KEY)
            .map(|record| {
                ResourceBook::read_content(&record.content, alias)
                    .map_err(|_| record.observed_at_unix_ms)
            }) {
            None => ResourceBook::default(),
            Some(Ok(book)) => book,
            Some(Err(written_unix_ms)) => {
                lost = Some(LostBook::met(lost, written_unix_ms));
                ResourceBook::default()
            }
        };
        // What the memory of the proofs keeps; nothing where a thread ended while it held them.
        let proofs = asked.and_then(|_| self.book_use.proofs.lock().ok());
        let mut keys = BTreeMap::new();
        for (fact_key, row) in book.rows() {
            // A key the store holds no record of is unknown as it is.
            let Some(record) = book_base(&facts, &scope, fact_key) else {
                continue;
            };
            let left_to_a_step = row.state == ResourceBookState::InForce && row.runs == 0;
            let waits = since.is_some_and(|since| awaits_reading(row, &record, since, now_unix_ms))
                || (left_to_a_step && asked.is_some_and(|asked| !asked.leases_held));
            let state = if waits {
                Some(GivenBookState::Stopped {
                    as_of_unix_ms: row.as_of_unix_ms,
                })
            } else {
                // Turned off, a row says nothing but that its key waits.
                row_state(row, &record).filter(|_| on)
            };
            if let Some(state) = state {
                let covering = asked.and_then(|asked| {
                    covering_run(&CoveringLook {
                        spending: asked.spending,
                        leases_held: asked.leases_held,
                        given: state,
                        row,
                        record: &record,
                        kept: proofs
                            .as_ref()
                            .and_then(|proofs| proofs.kept(alias, fact_key)),
                        catalog_hash: asked
                            .catalog
                            .map(|catalog| catalog.generation().catalog_hash()),
                        capacity_since_unix_ms: asked.catalog.and_then(|catalog| {
                            capacity_since(catalog, &facts, &scope, alias, fact_key)
                        }),
                    })
                    .map(str::to_owned)
                });
                keys.insert(
                    fact_key.to_owned(),
                    BookedKey {
                        given: GivenBook {
                            record_observed_at_unix_ms: record.observed_at_unix_ms,
                            state,
                        },
                        covering,
                        base: Some(BookedBase {
                            observed_at_unix_ms: row.base_observed_at_unix_ms,
                            runs: row.runs,
                        }),
                        stopped_by: ended_by(row).or(waits.then_some(not_taken)),
                    },
                );
            }
        }
        let lost =
            lost.and_then(|lost| Self::give_lost_keys(alias, &facts, now_unix_ms, lost, &mut keys));
        // Every key booked before the switch was turned off was read since.
        let settled = !on && keys.is_empty();
        Ok(Some(BookLook {
            keys,
            lost,
            settled,
        }))
    }

    /// Workflow #522 BOOK-B4a-3: the keys the instance `alias`'s unreadable book `lost` may have booked
    /// ([`LostBook`]), each stopped in `keys` while its record is not known to be newer:
    /// a record the Runtime published from a reading of a package, or an adjustment of one, that has
    /// not expired at `now_unix_ms`, until a real reading observed after the book was written is
    /// seen. Answers what is left to note of the book, `None` once no such key is left. Workflow #522
    /// BOOK-B5-1: a key whose row in the book written since ended by itself keeps that row's word.
    fn give_lost_keys(
        alias: &str,
        facts: &InstanceFactStore,
        now_unix_ms: u64,
        lost: LostBook,
        keys: &mut BTreeMap<String, BookedKey>,
    ) -> Option<LostBook> {
        let LostBook {
            written_unix_ms,
            mut read,
        } = lost;
        let mut unread = false;
        for (record, reading) in facts.own_package_readings(alias) {
            if reading && record.observed_at_unix_ms > written_unix_ms {
                read.insert(record.key.clone());
            }
            let holds_amount = matches!(
                &record.content,
                FactContent::Inline {
                    value: ContractFactValue::Integer(_),
                }
            );
            if read.contains(&record.key)
                || !holds_amount
                || record
                    .expires_at_unix_ms
                    .is_some_and(|expires| expires < now_unix_ms)
            {
                continue;
            }
            unread = true;
            // The key's row in the book written since, when that row ended by itself.
            let ended = keys.get(&record.key).filter(|key| {
                !matches!(
                    key.stopped_by,
                    None | Some(PoolBookStop::BookUnwritten | PoolBookStop::SwitchedOff)
                )
            });
            let (base, stopped_by) = match ended {
                Some(key) => (key.base, key.stopped_by),
                None => (None, Some(PoolBookStop::BookUnreadable)),
            };
            keys.insert(
                record.key.clone(),
                BookedKey {
                    given: GivenBook {
                        record_observed_at_unix_ms: record.observed_at_unix_ms,
                        state: GivenBookState::Stopped {
                            as_of_unix_ms: written_unix_ms,
                        },
                    },
                    covering: None,
                    base,
                    stopped_by,
                },
            );
        }
        unread.then_some(LostBook {
            written_unix_ms,
            read,
        })
    }

    /// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, rulings 7 and 11): the start
    /// ends every row in force of every instance whose book the store holds, its device attached
    /// or not (`restart`): what a run cut off by the stop did is not known, so each booked key is
    /// read once. A book in the store brings books into use from this start. The write's subject
    /// names this start (the instant it loaded the instance facts). Only a broken store fails it.
    pub(super) fn end_resource_books_on_start(&self) -> RuntimeHostResult<()> {
        let aliases = lock(&self.facts, ResourceBookLocation::Stop)?
            .instances_holding(RESOURCE_BOOK_FACT_KEY);
        if aliases.is_empty() {
            return Ok(());
        }
        self.book_use.begin(self.instance_facts_loaded_at_unix_ms);
        let subject = format!("start-{}", self.instance_facts_loaded_at_unix_ms);
        for alias in aliases {
            self.stop_resource_book(&alias, ResourceBookEndReason::Restart, None, &subject);
        }
        Ok(())
    }

    /// Workflow #522 BOOK-B2 (ruling 7): an input no run sent (a client's `Input`, a Lab
    /// operation's, the Runtime's reset of a stopped run) on the instance `instance_id`, from the
    /// request `request_id`, reached its device: while books are in use, the instance moved (no
    /// reading before now opens a row) and its book stops (`outside_input`). Nothing fails here.
    pub(super) fn book_outside_input(&self, instance_id: InstanceId, request_id: RequestId) {
        if self.book_use.since().is_none() {
            return;
        }
        let alias = match lock(&self.registered_instances, ResourceBookLocation::Stop) {
            Ok(instances) => instances
                .get(&instance_id)
                .map(|instance| instance.instance_alias.clone()),
            Err(error) => {
                // No alias to name: the instance's identifier stands for it.
                let instance = book_identifier_text(&instance_id).unwrap_or_default();
                self.record_book_notes(BookNotes::failed(
                    &instance,
                    ResourceBookLocation::Stop,
                    error,
                ));
                return;
            }
        };
        let Some(alias) = alias else {
            return;
        };
        self.note_instance_moved(&alias, instance_id, OutsideMove::Input);
        match book_identifier_text(&request_id) {
            Some(request) => self.stop_resource_book(
                &alias,
                ResourceBookEndReason::OutsideInput,
                Some(&request),
                &request,
            ),
            None => self.record_book_notes(BookNotes::failed(
                &alias,
                ResourceBookLocation::Stop,
                identifier_untold(ResourceBookLocation::Stop),
            )),
        }
    }

    /// Workflow #522 BOOK-B2: a client's pause of the instance `alias` (a takeover), until
    /// `expires_at_unix_ms` when it has a deadline, from the request `request_id`: while books are
    /// in use, the instance moved until the pause ends (its deadline at the latest; a resume before
    /// it ends it then, the coordinator's rulings of 12-20, the second fix round's ruling 13) and
    /// its book stops (`takeover`). Nothing fails here.
    pub(super) fn book_takeover(
        &self,
        alias: &str,
        expires_at_unix_ms: Option<u64>,
        request_id: RequestId,
    ) {
        if self.book_use.since().is_none() {
            return;
        }
        self.note_alias_moved(
            alias,
            OutsideMove::TakenOver {
                until_unix_ms: expires_at_unix_ms,
            },
        );
        match book_identifier_text(&request_id) {
            Some(request) => self.stop_resource_book(
                alias,
                ResourceBookEndReason::Takeover,
                Some(&request),
                &request,
            ),
            None => self.record_book_notes(BookNotes::failed(
                alias,
                ResourceBookLocation::Stop,
                identifier_untold(ResourceBookLocation::Stop),
            )),
        }
    }

    /// Workflow #522 BOOK-B2: a takeover of the instance `alias` ended (a client's resume of it):
    /// while books are in use, no reading before now opens a row, and (the second fix round's
    /// ruling 13) the takeover's deadline no longer counts. Nothing fails here.
    pub(super) fn book_takeover_ended(&self, alias: &str) {
        if self.book_use.since().is_none() {
            return;
        }
        self.note_alias_moved(alias, OutsideMove::Resumed);
    }

    /// [`Self::note_instance_moved`] of the instance registered as `alias`; one no longer
    /// registered has nothing to open.
    fn note_alias_moved(&self, alias: &str, how: OutsideMove) {
        let instance_id = match lock(&self.registered_instances, ResourceBookLocation::Stop) {
            Ok(instances) => instances
                .iter()
                .find(|(_, instance)| instance.instance_alias == alias)
                .map(|(instance_id, _)| *instance_id),
            Err(error) => {
                self.record_book_notes(BookNotes::failed(alias, ResourceBookLocation::Stop, error));
                return;
            }
        };
        if let Some(instance_id) = instance_id {
            self.note_instance_moved(alias, instance_id, how);
        }
    }

    /// Notes on the activity table that the instance `instance_id` moved now, as `how` says (a
    /// takeover's deadline kept apart until a resume ends it, the second fix round's ruling 13). A
    /// clock that cannot be read notes the end of time: no reading opens a row on the instance until
    /// the next start. What goes wrong is told at a run's end for an unbooked run's end (the
    /// coordinator's rulings of 12-20, ruling 19), else at the stop outside a run.
    fn note_instance_moved(&self, alias: &str, instance_id: InstanceId, how: OutsideMove) {
        let location = match how {
            OutsideMove::UnbookedRunEnd { .. } => ResourceBookLocation::BookRun,
            OutsideMove::Input | OutsideMove::TakenOver { .. } | OutsideMove::Resumed => {
                ResourceBookLocation::Stop
            }
        };
        let now_unix_ms = match self.clock.sample() {
            Ok(sample) => sample.unix_ms,
            Err(error) => {
                self.record_book_notes(BookNotes::failed(alias, location, error));
                u64::MAX
            }
        };
        if let Err(error) = self
            .instance_activities
            .note_moved(instance_id, now_unix_ms, how)
        {
            self.record_book_notes(BookNotes::failed(alias, location, error));
        }
    }

    /// Workflow #522 BOOK-B2 (rulings 5 and 8): what one write of a book met, recorded once its
    /// gate is released: the unreadable record it replaced (`resource_book_record_unreadable`),
    /// each key whose row ended `underflow` (`resource_book_underflow`), and each failure of the
    /// write (a refusal of the store, a lock, the clock, a row the format could not take, a
    /// confirmation that could not be counted: `resource_book_unwritten` with its cause). Each is
    /// one Warning `runtime.failed` with system links and the same line in the daemon's log; none
    /// names an amount. Nothing fails here: a warning that cannot be recorded is still in the log.
    /// Workflow #522 BOOK-B4a-3: every `resource_book_unwritten` leaves here, so what was not noted
    /// against the instance's rows in the write's own hold of the gate is noted here
    /// ([`Self::doubt_book`]). Workflow #515: with them, no warning, each reading of the run that matched
    /// its row ([`Self::record_resource_book_match`]).
    pub(super) fn record_book_notes(&self, mut notes: BookNotes) {
        self.doubt_book(&mut notes);
        let operation = notes.operation;
        if let Some(defect) = &notes.unreadable {
            self.record_resource_book_unreadable(&notes.alias, defect);
        }
        for drift in &notes.drifts {
            self.record_resource_book_drift(notes.links.clone(), &notes.alias, operation, drift);
        }
        for matched in &notes.matches {
            self.record_resource_book_match(notes.links.clone(), &notes.alias, operation, matched);
        }
        for (fact_key, runs) in &notes.underflows {
            self.record_resource_book_warning(
                Outcome::new(ResourceBookCode::Underflow)
                    .operation(operation)
                    .alias(notes.alias.as_str())
                    .fact_key(fact_key.as_str())
                    .booked_runs(*runs),
                operation,
            );
        }
        for fact_key in &notes.unwritten {
            self.record_resource_book_warning(
                Outcome::new(ResourceBookCode::Unwritten)
                    .operation(operation)
                    .alias(notes.alias.as_str())
                    .fact_key(fact_key.as_str())
                    .resource_book_problem(ResourceBookProblem::KeysExceeded),
                operation,
            );
        }
        if let Some(why) = &notes.uncounted {
            self.record_resource_book_warning(
                Outcome::new(ResourceBookCode::Unwritten)
                    .operation(operation)
                    .alias(notes.alias.as_str())
                    .caused_by(why.clone()),
                operation,
            );
        }
        if let Some(refusal) = &notes.refused {
            // A fatal failure (a broken store, ledger or lock, which every other path of the
            // Runtime meets too) latches the Runtime as every fact publication's does, once the
            // run's terminal is committed; the warning still says where it was met.
            if refusal.is_fatal() {
                let _ = self.fatal.mark(refusal.clone());
            }
            self.record_resource_book_warning(
                Outcome::new(ResourceBookCode::Unwritten)
                    .operation(operation)
                    .alias(notes.alias.as_str())
                    .caused_by(refusal.outcome()),
                operation,
            );
        }
    }

    /// One Warning `runtime.failed` with system links carrying `outcome`, a book's warning at
    /// `location`, handed to the daemon's log too. A warning the ledger cannot take is still in
    /// the log, beside the failure that kept it out.
    fn record_resource_book_warning(&self, outcome: Outcome, location: ResourceBookLocation) {
        let recorded = self.events.system_links().and_then(|links| {
            self.append_event_raw(
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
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
            )
        });
        self.fatal.report_warning(&outcome);
        if let Err(error) = recorded {
            self.fatal.report_warning(&error.outcome());
        }
    }

    /// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 23): one Warning
    /// `runtime.failed` `resource_book_drift` under `links`, the links of the run whose reading it
    /// was (system links without them), for the reading of `drift`'s key on the instance `alias`
    /// that lay outside what its book expected: the key, the runs its row had booked, its base's
    /// and its `as_of` instants, its first and latest runs and how far outside it lay (`drift_by`),
    /// never the reading or the expectation. The daemon's log line names the code, the operation,
    /// the instance and the key alone, no number. A warning the ledger cannot take is still in the
    /// log, beside the failure that kept it out.
    fn record_resource_book_drift(
        &self,
        links: Option<EventLinksDraft>,
        alias: &str,
        location: ResourceBookLocation,
        drift: &BookDrift,
    ) {
        let logged = Outcome::new(ResourceBookCode::Drift)
            .operation(location)
            .alias(alias)
            .fact_key(drift.fact_key.as_str());
        let mut outcome = logged
            .clone()
            .booked_runs(drift.runs)
            .base_observed_at_unix_ms(drift.base_observed_at_unix_ms)
            .book_as_of_unix_ms(drift.as_of_unix_ms)
            .drift_by(drift.by);
        if let Some(run) = &drift.first_run {
            outcome = outcome.first_run_id(run.as_str());
        }
        if let Some(run) = &drift.last_run {
            outcome = outcome.last_run_id(run.as_str());
        }
        let links = match links {
            Some(links) => Ok(links),
            None => self.events.system_links(),
        };
        let recorded = links.and_then(|links| {
            self.append_event_raw(
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::NotPerformed,
                    outcome,
                    DiagnosticDetailDraft::new(
                        "resource_book",
                        HostLocation::CommitFact,
                        "runtime_host",
                        location.as_str(),
                    ),
                    AuditInput::new(),
                ),
            )
        });
        self.fatal.report_warning(&logged);
        if let Err(error) = recorded {
            self.fatal.report_warning(&error.outcome());
        }
    }

    /// Workflow #515, since 0.12.205: one Info `runtime.lifecycle_observed` `resource_book_matched` under
    /// `links`, the links of the run whose reading it was (system links without them), for the reading of
    /// `matched`'s key on the instance `alias` that was what its book expected: the key, whether one value
    /// alone would have matched (`match_exact`; a reading within a range does not say that the booked
    /// amount is right), and the first run that booked on the row it was compared with, where one did;
    /// nothing of how much there was, was booked or was expected. It is in the phase
    /// `device_state_observed`, which takes any outcome, and no `runtime.failed`: that is counted among the
    /// failures, and ends every fact that lists the type in its `invalidate_on`. One the ledger cannot take
    /// is a line of the daemon's log, beside the failure that kept it out; one the ledger took is no line
    /// there.
    fn record_resource_book_match(
        &self,
        links: Option<EventLinksDraft>,
        alias: &str,
        location: ResourceBookLocation,
        matched: &BookMatch,
    ) {
        let mut outcome = Outcome::new(ResourceBookCode::Matched)
            .operation(location)
            .alias(alias)
            .fact_key(matched.fact_key.as_str())
            .match_exact(matched.exact);
        if let Some(run) = &matched.first_run {
            outcome = outcome.first_run_id(run.as_str());
        }
        let links = match links {
            Some(links) => Ok(links),
            None => self.events.system_links(),
        };
        let recorded = links.and_then(|links| {
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                RuntimePayloadDraft::lifecycle_observed(
                    self.owner_epoch,
                    RuntimeLifecyclePhase::DeviceStateObserved {
                        outcome: outcome.clone(),
                    },
                    AuditInput::new(),
                ),
            )
        });
        if let Err(error) = recorded {
            self.fatal.report_warning(&outcome);
            self.fatal.report_warning(&error.outcome());
        }
    }

    /// One Warning `runtime.failed` with system links carrying `resource_book_record_unreadable`
    /// for the instance `alias`'s record and why it cannot be read, handed to the daemon's log
    /// too; it names no amount.
    fn record_resource_book_unreadable(&self, alias: &str, defect: &ResourceBookDefect) {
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
        self.record_resource_book_warning(outcome, ResourceBookLocation::Write);
    }
}

/// The active record of `fact_key` under exactly `scope` as a book reads it; `None` without one, or
/// for one whose event has no text.
fn book_base(facts: &InstanceFactStore, scope: &FactScope, fact_key: &str) -> Option<BookBase> {
    let (record, _, event_id) = facts.active_revision(scope, fact_key)?;
    Some(BookBase {
        event: book_identifier_text(&event_id)?,
        value: match &record.content {
            FactContent::Inline {
                value: ContractFactValue::Integer(value),
            } if *value >= 0 => Some(*value),
            _ => None,
        },
        observed_at_unix_ms: record.observed_at_unix_ms,
        expires_at_unix_ms: record.expires_at_unix_ms,
        reading: facts.active_is_reading(scope, fact_key),
    })
}

/// Workflow #522 BOOK-B4b-4b: since when the capacity up to which the pools of `catalog` regenerate the key
/// `fact_key` of the instance `alias` has been what it is now, `scope` that instance's own: 0 where the
/// key does not regenerate, or the catalog writes the capacity; else since the store's record of the
/// capacity's fact has held it. `None` where that fact has no record, and where pools of different rules,
/// or of a wider scope, regenerate the key ([`key_regeneration`]).
fn capacity_since(
    catalog: &LoadedCatalog,
    facts: &InstanceFactStore,
    scope: &FactScope,
    alias: &str,
    fact_key: &str,
) -> Option<u64> {
    let pools = &catalog.compiled().catalog().pools.pools;
    match key_regeneration(pools, alias, fact_key) {
        KeyRegeneration::Never => Some(0),
        KeyRegeneration::By { pool, .. } => match &pool.capacity {
            actingcommand_policy::PoolCapacity::Constant(_) => Some(0),
            actingcommand_policy::PoolCapacity::Fact(reference) => facts
                .active_record_since(scope, &reference.fact_key)
                .map(|(_, since_unix_ms)| since_unix_ms),
        },
        KeyRegeneration::Unknown => None,
    }
}

/// Workflow #522 BOOK-B4a-3: the identity of what one instance's book gives an evaluation: each
/// key's row, in key order. Workflow #522 BOOK-B4b-4b: with a row that stands for the runs before it, each
/// such key and the run it is marked by too, so that a mark given or taken back is another identity;
/// without one, the bytes hashed are those of before there were marks.
fn given_book_identity(rows: &BTreeMap<String, GivenKey>) -> RuntimeHostResult<String> {
    // A key's name, its record's observation, the booked and the spendable value (none once its
    // row stopped) and when they were last set.
    type GivenRow<'a> = (&'a str, u64, Option<(u64, u64)>, u64);
    let covering = rows
        .iter()
        .filter_map(|(fact_key, row)| Some((fact_key.as_str(), row.covering.as_deref()?)))
        .collect::<Vec<_>>();
    let rows = rows
        .iter()
        .map(|(fact_key, GivenKey { book: given, .. })| {
            let (amounts, as_of_unix_ms) = match given.state {
                GivenBookState::InForce {
                    value,
                    spendable,
                    as_of_unix_ms,
                } => (Some((value, spendable)), as_of_unix_ms),
                GivenBookState::Stopped { as_of_unix_ms } => (None, as_of_unix_ms),
            };
            (
                fact_key.as_str(),
                given.record_observed_at_unix_ms,
                amounts,
                as_of_unix_ms,
            )
        })
        .collect::<Vec<GivenRow<'_>>>();
    let bytes = if covering.is_empty() {
        serde_json::to_vec(&rows)
    } else {
        serde_json::to_vec(&(rows, covering))
    }
    .map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::FactSnapshotEncodeFailed,
            HostLocation::HashPolicyFactSnapshot,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// Workflow #522 BOOK-B4a-1: the evaluation time of the instant `at_unix_ms` by the sample `now` of
/// the Runtime clock: its monotonic coordinate as far from the sample's as the instant is.
fn time_at(now: EvaluationTime, at_unix_ms: u64) -> EvaluationTime {
    EvaluationTime {
        unix_ms: at_unix_ms,
        monotonic_ms: now
            .monotonic_ms
            .saturating_add(at_unix_ms.saturating_sub(now.unix_ms))
            .saturating_sub(now.unix_ms.saturating_sub(at_unix_ms)),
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

/// Workflow #522 BOOK-B4b-4b, test only: what an evaluation is given of one instance's book.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GivenBookForTest {
    /// By key: what its row says, and the run it is marked by where it stands for the runs before it.
    pub(crate) rows: BTreeMap<String, (GivenBook, Option<String>)>,
    /// What of it the inputs' identity holds; `None` where no book is given.
    pub(crate) identity: Option<String>,
}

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

    /// Workflow #522 BOOK-B2, test only: since when books are in use on this host.
    pub(crate) fn book_use_since_for_test(&self) -> RuntimeHostResult<Option<u64>> {
        Ok(self
            .shared_ref(ResourceBookLocation::Stop)?
            .book_use
            .since())
    }

    /// Workflow #522 BOOK-B2, test only: books come into use on this host from `at_unix_ms`, as
    /// they do at a start that finds a book in the store.
    pub(crate) fn begin_book_use_for_test(&self, at_unix_ms: u64) -> RuntimeHostResult<()> {
        self.shared_ref(ResourceBookLocation::Stop)?
            .book_use
            .begin(at_unix_ms);
        Ok(())
    }

    /// Workflow #522 BOOK-B3, test only: how many times the comparison of readings has read an
    /// instance's book on this host, and how many keys it has read a record or a rule of.
    pub(crate) fn book_reconciliation_reads_for_test(&self) -> RuntimeHostResult<(usize, usize)> {
        let book_use = &self.shared_ref(ResourceBookLocation::BookRun)?.book_use;
        Ok((
            book_use.reconciliation_book_reads.load(Ordering::Acquire),
            book_use.reconciliation_reads.load(Ordering::Acquire),
        ))
    }

    /// Workflow #522 BOOK-B3, test only: the next read of the rules of a run's readings fails, as a
    /// catalog that cannot be read does.
    pub(crate) fn refuse_book_rules_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(ResourceBookLocation::BookRun)?
            .book_use
            .rules_refused
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #522 BOOK-B4a-3, test only: the next write of a resource book on this host is
    /// refused, as a store that does not take it refuses it.
    pub(crate) fn refuse_book_write_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(ResourceBookLocation::Write)?
            .book_use
            .write_refused
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #522 BOOK-B4a-3, test only: how many failed writes of a book on this host were noted
    /// against their rows only once the fact write gate was free.
    pub(crate) fn late_book_doubts_for_test(&self) -> RuntimeHostResult<usize> {
        Ok(self
            .shared_ref(ResourceBookLocation::Write)?
            .book_use
            .late_doubts
            .load(Ordering::Acquire))
    }

    /// Workflow #522 BOOK-B4a-3, test only: how many times the inputs of an evaluation or an
    /// admission have read an instance's book on this host.
    pub(crate) fn given_book_reads_for_test(&self) -> RuntimeHostResult<usize> {
        Ok(self
            .shared_ref(ResourceBookLocation::Write)?
            .book_use
            .given_book_reads
            .load(Ordering::Acquire))
    }

    /// Workflow #522 BOOK-B5-1, test only: how many times a view of the pools has read an instance's
    /// book on this host.
    pub(crate) fn viewed_book_reads_for_test(&self) -> RuntimeHostResult<usize> {
        Ok(self
            .shared_ref(ResourceBookLocation::Write)?
            .book_use
            .viewed_book_reads
            .load(Ordering::Acquire))
    }

    /// Workflow #522 BOOK-B4b-1, test only: the package contents proved for `fact_key` on the instance
    /// `alias`.
    pub(crate) fn proved_book_contents_for_test(
        &self,
        alias: &str,
        fact_key: &str,
    ) -> RuntimeHostResult<Vec<String>> {
        Ok(self
            .shared_ref(ResourceBookLocation::BookRun)?
            .book_use
            .proofs
            .lock()
            .expect("the proofs of the books")
            .proved(alias, fact_key))
    }

    /// Workflow #522 BOOK-B4b-4a, test only: what the proofs keep of the latest row of `fact_key` on the
    /// instance `alias`.
    pub(crate) fn book_row_contents_for_test(
        &self,
        alias: &str,
        fact_key: &str,
    ) -> RuntimeHostResult<Option<crate::book_proof::RowContents>> {
        Ok(self
            .shared_ref(ResourceBookLocation::BookRun)?
            .book_use
            .proofs
            .lock()
            .expect("the proofs of the books")
            .row(alias, fact_key)
            .cloned())
    }

    /// Workflow #522 BOOK-B4b-4b, test only: notes `proof` beside the books as the end of a run on the
    /// instance `alias`, of the package content `content`, does.
    pub(crate) fn note_book_proof_for_test(
        &self,
        alias: &str,
        content: &str,
        proof: &RunProof,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(ResourceBookLocation::BookRun)?
            .book_use
            .note_proof(alias, Some(content), proof, false);
        Ok(())
    }

    /// Workflow #522 BOOK-B4b-4b, test only: what an evaluation now would be given of the instance
    /// `alias`'s book, read as the evaluation reads it, and noting what it notes.
    pub(crate) fn given_book_for_test(&self, alias: &str) -> RuntimeHostResult<GivenBookForTest> {
        let operation = HostLocation::ProjectPolicyFacts;
        let shared = self.shared_ref(operation)?;
        let policy = lock(shared.policy()?, operation)?;
        let catalog = policy.active_loaded();
        let _gate = lock(&shared.fact_write_gate, operation)?;
        let switches = shared.resource_book_context(&[alias], operation)?;
        let rows = shared.given_rows_under_gate(
            alias,
            switches[alias],
            shared.clock.sample()?.unix_ms,
            catalog.as_ref(),
        )?;
        Ok(GivenBookForTest {
            identity: rows.as_ref().map(given_book_identity).transpose()?,
            rows: rows
                .into_iter()
                .flatten()
                .map(|(fact_key, row)| (fact_key, (row.book, row.covering)))
                .collect(),
        })
    }

    /// Workflow #522 BOOK-B4b-4a, test only: the guard of the book of the run of the request
    /// `request_id`, which goes on, is dropped by a panic, as when the run's execution is left by one.
    pub(crate) fn unwind_book_guard_for_test(
        &self,
        request_id: RequestId,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(ResourceBookLocation::Stop)?;
        let control = lock(&shared.contained_runs, ResourceBookLocation::Stop)?
            .get(&request_id)
            .cloned()
            .expect("a run that goes on");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _book = BookUntilTerminal::of(shared, control);
            panic!("the run's execution is left by a panic");
        }));
        assert!(unwound.is_err(), "the panic went through the guard");
        Ok(())
    }

    /// Workflow #522 BOOK-B5-1, test only: what is noted of the instance `alias`'s book beside it, as
    /// text to compare.
    pub(crate) fn book_doubt_for_test(&self, alias: &str) -> RuntimeHostResult<String> {
        let noted = self
            .shared_ref(ResourceBookLocation::Write)?
            .book_use
            .noted(alias);
        Ok(format!("{noted:?}"))
    }
}
