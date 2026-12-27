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
//! proof.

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
    /// Each content, and whether it booked a change; `None` stands for one that is not known (its
    /// preparation measured none, or it booked before this memory began), which is never proved.
    contents: BTreeMap<Option<String>, bool>,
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
            Compared::Matched { own } => {
                self.proved.extend(
                    row.into_iter()
                        .flat_map(|row| &row.contents)
                        .filter(|(_, changed)| **changed)
                        .filter_map(|(content, _)| content.clone()),
                );
                if own {
                    self.proved.extend(content.map(str::to_owned));
                }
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
            *row.contents.entry(content).or_default() |= booked.changed;
            return;
        }
        let mut contents = BTreeMap::from([(content, booked.changed)]);
        if !booked.opened {
            // Runs this memory did not see booked on the row before.
            contents.insert(None, true);
        }
        self.row = Some(RowContents {
            first_run: booked.first_run.clone(),
            contents,
        });
    }
}
