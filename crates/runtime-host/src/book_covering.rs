// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B4b-4b (since 0.12.198; `contracts/resource-readings.md`, "Bookings", *A row that
//! stands for the runs before it*): whether one key's row may stand for the runs before it, so that the
//! scheduler goes on by it where it would else wait for a reading after each run that was told its turns
//! (`actingcommand_policy::GivenBooks::give_covering`). What is spent by it cannot be taken back.
//!
//! One function says it, [`covering_run`], and every condition in it must hold. Each is asked as "is it
//! known that": what is not known, not recognised or no longer remembered is no, and the key is read as
//! without the mark. A condition that fails costs one reading, never a wrong one.
//!
//! What it does not see, and the contract names: an amount a package declares too small by less than a
//! reading of a key that regenerates can tell, a price that changed since the last match, a package that
//! takes a key and does not say so, and what is spent outside the Runtime. The declared `max_runs` and the
//! reading's expiry bound those: at either the key is read, and the reading is compared with the row while
//! it stands (`crate::book_proof`, "Never compared", for a row that stops before).

use crate::book_proof::KeptRow;
use crate::resource_booking::BookBase;
use actingcommand_contract::{ResourceBookRow, ResourceBookState};
use actingcommand_policy::GivenBookState;

/// One key's row and what is known of it, in one hold of the fact write gate.
pub(crate) struct CoveringLook<'a> {
    /// `scheduling.resource_book.spending` in effect for the instance: off where the book is not read.
    pub(crate) spending: bool,
    /// Every run that goes on on the instance, and whose end its book does not hold yet, has its lease.
    pub(crate) leases_held: bool,
    /// What the evaluation is given of the row.
    pub(crate) given: GivenBookState,
    pub(crate) row: &'a ResourceBookRow,
    /// The key's active record, which the row rests on.
    pub(crate) record: &'a BookBase,
    /// What the memory of the proofs keeps of the key; `None` where it keeps no row of it or cannot be
    /// read.
    pub(crate) kept: Option<KeptRow<'a>>,
    /// The hash of the catalog in force; `None` where none is.
    pub(crate) catalog_hash: Option<&'a str>,
    /// Since when the key's capacity has been what it is: 0 where no fact holds one of a pool that
    /// regenerates the key; `None` where that capacity, or by which rule the key regenerates, is not
    /// known.
    pub(crate) capacity_since_unix_ms: Option<u64>,
}

/// The run that set the row last, by which the row covers it (`last_run`), where the row may stand for
/// the runs before it; `None` where anything it takes does not hold.
pub(crate) fn covering_run<'a>(look: &CoveringLook<'a>) -> Option<&'a str> {
    let (row, kept) = (look.row, look.kept?);
    let seen = kept.row;
    let last_run = row.last_run.as_deref()?;
    // The content that opened the row by reading the key back, while it booked no change on it: the row's
    // base is that run's own reading after everything it did. Of the row's contents that one alone needs
    // no proof.
    let read_back = |content: &Option<String>, least: &Option<u64>| {
        content.is_some() && *content == seen.read_back && least.is_none()
    };
    let last_read_it_back = seen.read_back.is_some() && seen.first_run == seen.last_run;
    let stands = look.spending
        // A run whose lease is gone may have changed any key, and says so of the rows only as it ends.
        && look.leases_held
        // The row is in force, on the key's record, runs booked on it, and nothing is doubted of it.
        && matches!(look.given, GivenBookState::InForce { .. })
        && row.state == ResourceBookState::InForce
        && row.runs > 0
        // A run more would end it, and no reading is compared with a row that ended: at its last run the
        // key is read while it stands, so that a price gone wrong shows and takes the proof with it. A row
        // on which no package declared a bound has its reading's expiry alone.
        && seen.max_runs.is_none_or(|most| row.runs < most)
        // The memory speaks of this very row: the same first run and the same last one.
        && row.first_run.is_some()
        && seen.first_run == row.first_run
        && seen.last_run == row.last_run
        // Who booked on it and who handed it on is known, and a reading matched each of them.
        && !seen.contents.is_empty()
        && seen
            .contents
            .iter()
            .all(|(content, least)| read_back(content, least) || kept.proves(content.as_deref()))
        && seen.heads.iter().all(|head| kept.proves(head.as_deref()))
        // The last run changed something: one let through that found nothing to do says that the book, or
        // the page, is not what it was taken for.
        && (seen.last_changed || last_read_it_back)
        // A select step may take how many at once from what it sees.
        && !seen.chooses
        // One catalog, the one in force, since the row's first run.
        && look.catalog_hash.is_some()
        && seen.catalog_hash.as_deref() == look.catalog_hash
        // What comes back since the row was last set comes back up to the capacity of that time.
        && look
            .capacity_since_unix_ms
            .is_some_and(|since| since <= row.as_of_unix_ms)
        // A reading that never expires would let the row stand for ever.
        && look.record.expires_at_unix_ms.is_some();
    stands.then_some(last_run)
}
