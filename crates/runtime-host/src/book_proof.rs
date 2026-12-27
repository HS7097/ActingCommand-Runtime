// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b, question 4;
//! `contracts/resource-readings.md`, "Reconciliation", *Proved*): which packages' bookings of a key a
//! real reading has matched, per instance, key and package content, in memory only.
//!
//! - **Proved.** A real reading matched the key's row: each package content that booked a change on
//!   that row is proved for the key on that instance, and so is the reading's own when what was
//!   expected of it held a change of its run. A run that counted and booked no change proves nothing,
//!   and a reading that was not compared proves nothing either: only a match is told here
//!   ([`RunProof`]).
//! - **Too wide to prove** (Workflow #522 BOOK-B4b-2; the coordinator's rulings of 12-26 on B4b, 21:12,
//!   G). A key that regenerates matches anywhere in a range. A match proves a content only where the
//!   range is narrower than the smallest change that content booked on the row, so that one booked too
//!   few or too many would have shown; otherwise it is as if nothing had been compared: it proves
//!   nothing and takes nothing back. A key that does not regenerate has a range of one value.
//! - **Taken back.** A reading drifted from the row: every content that booked on it, and the
//!   reading's own, is proved no more; every content of the key when which ones booked on the row is
//!   not known.
//! - **Proved again.** A start knows none (every row in force ends there too). A package whose content
//!   changed is another content, proved by its own bookings.
//!
//! Nothing reads it yet: no evaluation, no admission and no view differs by it. A write of the book
//! the store refused leaves what it would have booked and matched out of here, and a drift takes back
//! all the same.
//!
//! For its first reader, the slice that marks a row as covering the runs before it (the chain's head,
//! `crate::resource_booking`, "Handed on"): a head that only hands the key on books nothing, so its
//! package's content is not noted here. Before a row it ran by is marked, that content must be proved
//! with the others, or a head whose package changed and takes some of the key would pass on its step's
//! proof. And (Workflow #522 BOOK-RB; the coordinator's rulings of 12-27 on B4b, supplement I) a run that
//! read a key back ("Read back" there) books no change, so its content is never proved by its own row and
//! needs no proof there: that row's base is the run's own real reading, taken after everything it did to
//! the key. A row such a run opened and no other booked on since is marked without one. Where runs that
//! book went on with that row, that one content stays exempt and every other on it must be proved: asked
//! of all of them, such a row could never be marked. `RowContents` does not tell it from the content of a
//! run that books and changed nothing (both hold `None`), which is not exempt, so that slice must first
//! note which content opened the row by reading back.

use crate::resource_booking::{BookedRun, Compared, ComparedRow, RunProof};
use std::collections::{BTreeMap, BTreeSet};

/// The contents proved, and what the row in force of each key was booked by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BookProofs {
    /// By instance alias, then fact key.
    keys: BTreeMap<String, BTreeMap<String, KeyProofs>>,
}

/// One key of one instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct KeyProofs {
    /// The latest row a run booked on.
    row: Option<RowContents>,
    /// The package contents a real reading matched.
    proved: BTreeSet<String>,
}

/// The package contents that booked on one row.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RowContents {
    /// The first run that booked on it, which names it.
    first_run: Option<String>,
    /// Each content, and the smallest change it booked, `None` for one that booked none; no content
    /// (`None`) stands for one that is not known (its preparation measured none, or it booked before
    /// this memory began), which is never proved.
    contents: BTreeMap<Option<String>, Option<u64>>,
}

/// Notes that `content` booked a change of `least` at its smallest, if any, among `contents`.
fn note_least(
    contents: &mut BTreeMap<Option<String>, Option<u64>>,
    content: Option<String>,
    least: Option<u64>,
) {
    let noted = contents.entry(content).or_default();
    *noted = noted.iter().copied().chain(least).min();
}

impl BookProofs {
    /// Notes what the end of a run on the instance `alias`, of the package content `content` (`None`
    /// when its preparation measured none), found and booked; `refused` when the store refused the
    /// write that would have booked it.
    pub(crate) fn note(
        &mut self,
        alias: &str,
        content: Option<&str>,
        proof: &RunProof,
        refused: bool,
    ) {
        for (fact_key, compared) in &proof.compared {
            if !refused || compared.found == Compared::Drifted {
                self.key(alias, fact_key).judge(content, compared);
            }
        }
        for (fact_key, booked) in &proof.booked {
            if !refused {
                self.key(alias, fact_key).book(content, booked);
            }
        }
    }

    fn key(&mut self, alias: &str, fact_key: &str) -> &mut KeyProofs {
        self.keys
            .entry(alias.to_owned())
            .or_default()
            .entry(fact_key.to_owned())
            .or_default()
    }

    /// Test only: whether the package content `content` is proved for `fact_key` on `alias`.
    #[cfg(test)]
    pub(crate) fn proves(&self, alias: &str, fact_key: &str, content: &str) -> bool {
        self.proved(alias, fact_key)
            .iter()
            .any(|proved| proved == content)
    }

    /// Test only: the package contents proved for `fact_key` on `alias`.
    #[cfg(test)]
    pub(crate) fn proved(&self, alias: &str, fact_key: &str) -> Vec<String> {
        self.keys
            .get(alias)
            .and_then(|keys| keys.get(fact_key))
            .into_iter()
            .flat_map(|key| key.proved.iter().cloned())
            .collect()
    }
}

impl KeyProofs {
    /// A real reading of a run of `content` was compared with the row `compared` names.
    fn judge(&mut self, content: Option<&str>, compared: &ComparedRow) {
        let row = self
            .row
            .as_ref()
            .filter(|row| row.first_run == compared.first_run);
        match compared.found {
            Compared::Matched { width, own } => {
                let mut contents = row.map(|row| row.contents.clone()).unwrap_or_default();
                if own.is_some() {
                    note_least(&mut contents, content.map(str::to_owned), own);
                }
                self.proved.extend(
                    contents
                        .into_iter()
                        .filter(|(_, least)| least.is_some_and(|least| width < least))
                        .filter_map(|(content, _)| content),
                );
            }
            Compared::Drifted => {
                match row {
                    Some(row) if row.contents.keys().all(Option::is_some) => {
                        for booked in row.contents.keys().flatten() {
                            self.proved.remove(booked);
                        }
                    }
                    _ => self.proved.clear(),
                }
                if let Some(content) = content {
                    self.proved.remove(content);
                }
            }
        }
    }

    /// A run of `content` booked as `booked` says.
    fn book(&mut self, content: Option<&str>, booked: &BookedRun) {
        let content = content.map(str::to_owned);
        if let Some(row) = self
            .row
            .as_mut()
            .filter(|row| !booked.opened && row.first_run == booked.first_run)
        {
            note_least(&mut row.contents, content, booked.least);
            return;
        }
        let mut contents = BTreeMap::from([(content, booked.least)]);
        if !booked.opened {
            // Runs this memory did not see booked on the row before.
            contents.insert(None, None);
        }
        self.row = Some(RowContents {
            first_run: booked.first_run.clone(),
            contents,
        });
    }
}
