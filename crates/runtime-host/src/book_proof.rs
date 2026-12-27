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
//!   few or too many would have shown; otherwise it is as if nothing had been compared, for that
//!   content ("Never compared" below). A key that does not regenerate has a range of one value.
//! - **A chain's head** (Workflow #522 BOOK-B4b-4a, since 0.12.198). A head that only hands the key on
//!   books nothing, and that it took nothing is not shown until a reading matches: one whose package
//!   changed and takes some of the key would else pass on its step's proof. So the content of each head
//!   that ran while the row stood is kept with the row's own. It booked no change to measure the range
//!   by: the smallest any run booked on the row stands for it, and where there is none it is not proved.
//!   A row a head opened waits for the first run that books on it, which goes on with the heads kept.
//!   A row a run opened itself holds no head from before it: its reading was taken after them.
//! - **Taken back.** A reading drifted from the row: every content that booked on it or handed it on,
//!   and the reading's own, is proved no more; every content of the key when which ones did is not
//!   known, and when no run had booked on the row yet.
//! - **Never compared** (Workflow #522 BOOK-B4b-4b, since 0.12.198). What was proved once holds only while
//!   each later row is compared too: a price that changed since is found by nothing else. A reading is
//!   compared only with a row in force on the record it replaces, so a row that stopped first, whatever
//!   stopped it (its `max_runs`, a failure, an end its package does not list, a takeover, an outside
//!   input), one whose record something else replaced and one a reset or an unknown rule kept from being
//!   compared would each let a wrong proof live on, row after row. So when another row takes the place of
//!   one no reading was compared with since it last changed, what was proved of every content on that row
//!   is taken back, as by a drift (every content of the key where one on it is not known); and a match in
//!   a range too wide to prove a content takes back what was proved of it. Each is proved again by the
//!   next reading that matches: one reading more, never a wrong one less.
//! - **Proved again.** A start knows none (every row in force ends there too). A package whose content
//!   changed is another content, proved by its own bookings.
//! - **What else is kept of a row** (Workflow #522 BOOK-B4b-4a, [`RowContents`]), for what lets a row
//!   stand for the runs before it: which content opened it by reading the key back, which is
//!   said at the run's end and never read off the row (a run that books and confirmed nothing leaves the
//!   same one, its base taken before what it did); the run that booked on it last, and whether it
//!   changed anything; the fewest `max_runs` declared on it; whether a package on it has a select step;
//!   and the catalog in force at each of those ends, when it was one alone and no other was put in force
//!   while the row stood ([`BookProofs::catalog_changed`]).
//!
//! **Its one reader** (Workflow #522 BOOK-B4b-4b, since 0.12.198) is `crate::book_covering`, where the
//! instance's `scheduling.resource_book.spending` is on: an evaluation and an admission of its intents
//! read it through [`BookProofs::kept`]; no view does. A write of the book
//! the store refused leaves what it would have booked and matched out of here, and a drift takes back
//! all the same.
//!
//! For that reader (Workflow #522 BOOK-RB; the coordinator's rulings of 12-27 on B4b,
//! supplement I): a run that read a key back ("Read back" in `crate::resource_booking`) books no change,
//! so its content is never proved by its own row and needs no proof there: that row's base is the run's
//! own real reading, taken after everything it did to the key. A row such a run opened and no other
//! booked on since is marked without one. Where runs that book went on with that row, that one content
//! stays exempt and every other on it must be proved: asked of all of them, such a row could never be
//! marked. Whatever is not known here is not proved: a row this memory did not see from its first run on
//! holds a content of nobody's.

use crate::resource_booking::{BookedRun, Compared, ComparedRow, HandedOn, RunProof};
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
    /// The latest row a run booked on or a chain's head handed on.
    row: Option<RowContents>,
    /// The package contents a real reading matched.
    proved: BTreeSet<String>,
}

/// Who may have changed the key while one row stood, and what a row that is to stand for the runs before
/// it is judged by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RowContents {
    /// The first run that booked on it, which names it; `None` for a row a chain's head opened and no
    /// run booked on yet.
    pub(crate) first_run: Option<String>,
    /// Workflow #522 BOOK-B4b-4a: the latest run that booked on it, and whether it booked a change.
    pub(crate) last_run: Option<String>,
    pub(crate) last_changed: bool,
    /// Each content that booked on it, and the smallest change it booked, `None` for one that booked
    /// none; no content (`None`) stands for one that is not known (its preparation measured none, or it
    /// booked before this memory began), which is never proved.
    pub(crate) contents: BTreeMap<Option<String>, Option<u64>>,
    /// Workflow #522 BOOK-B4b-4a: the content of each chain's head that opened the row or left it to its
    /// steps; no content (`None`) as in `contents`.
    pub(crate) heads: BTreeSet<Option<String>>,
    /// Workflow #522 BOOK-B4b-4a: the content of the run that opened the row by reading the key back;
    /// `None` for a row opened any other way, and where that content is not known.
    pub(crate) read_back: Option<String>,
    /// Workflow #522 BOOK-B4b-4a: a package that booked on it or handed it on has a select step.
    pub(crate) chooses: bool,
    /// Workflow #522 BOOK-B4b-4a: the hash of the catalog in force at the end of every run that booked on
    /// it or handed it on; `None` when there were several, when one is not known, and (BOOK-B4b-4b) once
    /// another was put in force while the row stood.
    pub(crate) catalog_hash: Option<String>,
    /// Workflow #522 BOOK-B4b-4b: the fewest `max_runs` a run that booked on it declared, past which a run
    /// ends it; `None` while none declared one.
    pub(crate) max_runs: Option<u32>,
    /// Workflow #522 BOOK-B4b-4b: a real reading was compared with the row since a run last booked on it or
    /// handed it on.
    pub(crate) compared: bool,
}

/// Workflow #522 BOOK-B4b-4b: what is kept of the latest row of one key, with the contents proved for
/// it. It is the stored row's only where both name the same first and last run.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KeptRow<'a> {
    pub(crate) row: &'a RowContents,
    /// The package contents a real reading matched.
    pub(crate) proved: &'a BTreeSet<String>,
}

impl KeptRow<'_> {
    /// Whether a real reading matched the package content `content`; never one that is not known.
    pub(crate) fn proves(&self, content: Option<&str>) -> bool {
        content.is_some_and(|content| self.proved.contains(content))
    }
}

impl RowContents {
    /// A row this memory sees from its beginning, at the end `proof` is of.
    fn begun(proof: &RunProof) -> Self {
        Self {
            catalog_hash: proof.catalog_hash.clone(),
            ..Self::default()
        }
    }

    /// A row this memory did not see from its beginning, `first_run` its first run: who changed the key
    /// while it stood is not known.
    fn unseen(first_run: Option<&str>) -> Self {
        Self {
            first_run: first_run.map(str::to_owned),
            contents: BTreeMap::from([(None, None)]),
            ..Self::default()
        }
    }

    /// Every content that may have changed the key while the row stood: those that booked on it and the
    /// heads that handed it on.
    fn everyone(&self) -> impl Iterator<Item = &Option<String>> {
        self.contents.keys().chain(&self.heads)
    }

    /// Notes what the run whose end `proof` is of says of itself, whichever way it left the row.
    fn note_run(&mut self, proof: &RunProof) {
        self.compared = false;
        self.chooses |= proof.chooses;
        if self.catalog_hash != proof.catalog_hash {
            self.catalog_hash = None;
        }
    }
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

/// Takes back from `proved` every content that may have changed the key while `row` stood; every one of
/// the key where that is not known: without a row, or with a content on it nobody knows.
fn take_back(proved: &mut BTreeSet<String>, row: Option<&RowContents>) {
    match row.filter(|row| row.everyone().all(Option::is_some)) {
        Some(row) => {
            for changed in row.everyone().flatten() {
                proved.remove(changed);
            }
        }
        None => proved.clear(),
    }
}

impl BookProofs {
    /// Notes what the end of a run on the instance `alias`, of the package content `content` (`None`
    /// when its preparation measured none), found and booked; `refused` when the store refused the
    /// write that would have booked it. A row the run handed on as it stood needs no write of it, so it
    /// is noted either way.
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
                self.key(alias, fact_key).book(content, booked, proof);
            }
        }
        for (fact_key, handed) in &proof.handed_on {
            if !refused || !handed.opened {
                self.key(alias, fact_key).hand_on(content, handed, proof);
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

    /// Workflow #522 BOOK-B4b-4b: what is kept of the latest row of `fact_key` on `alias`; `None` where no
    /// run booked on one, and no chain's head handed one on, since the start.
    pub(crate) fn kept(&self, alias: &str, fact_key: &str) -> Option<KeptRow<'_>> {
        let KeyProofs { row, proved } = self.keys.get(alias)?.get(fact_key)?;
        row.as_ref().map(|row| KeptRow { row, proved })
    }

    /// Workflow #522 BOOK-B4b-4b: another catalog was put in force. What it declares of a key, how fast it
    /// comes back and which task takes it, is not what the runs on the rows that stand were judged by, so
    /// no catalog is the one of their runs from here on, the one before included should it come back.
    pub(crate) fn catalog_changed(&mut self) {
        let keys = self.keys.values_mut().flat_map(BTreeMap::values_mut);
        for row in keys.filter_map(|key| key.row.as_mut()) {
            row.catalog_hash = None;
        }
    }

    /// Workflow #522 BOOK-B4b-4a, test only: [`Self::kept`]'s row alone.
    #[cfg(test)]
    pub(crate) fn row(&self, alias: &str, fact_key: &str) -> Option<&RowContents> {
        self.kept(alias, fact_key).map(|kept| kept.row)
    }
}

impl KeyProofs {
    /// A real reading of a run of `content` was compared with the row `compared` names.
    fn judge(&mut self, content: Option<&str>, compared: &ComparedRow) {
        let Self { row, proved } = self;
        let mut row = row
            .as_mut()
            .filter(|row| row.first_run == compared.first_run);
        if let Some(row) = &mut row {
            row.compared = true;
        }
        let row = row.as_deref();
        match compared.found {
            Compared::Matched { width, own } => {
                let mut contents = row.map(|row| row.contents.clone()).unwrap_or_default();
                if own.is_some() {
                    note_least(&mut contents, content.map(str::to_owned), own);
                }
                // A head booked nothing: the smallest change on the row stands for it.
                let least = contents.values().flatten().copied().min();
                let heads = row.map(|row| row.heads.clone()).unwrap_or_default();
                let heads = heads.into_iter().map(|head| (head, least));
                // One that booked no change is as it was: a match says nothing of what it books.
                for (content, least) in contents.into_iter().chain(heads) {
                    let (Some(content), Some(least)) = (content, least) else {
                        continue;
                    };
                    if width < least {
                        proved.insert(content);
                    } else {
                        proved.remove(&content);
                    }
                }
            }
            Compared::Drifted => {
                take_back(proved, row.filter(|row| row.first_run.is_some()));
                if let Some(content) = content {
                    proved.remove(content);
                }
            }
        }
    }

    /// The kept row, taken out, where it is the one a run came to (`is_it`). Else another row takes its
    /// place: one no reading was compared with since it last changed leaves nothing of its contents
    /// proved ("Never compared" above).
    fn went_on_with(&mut self, is_it: impl FnOnce(&RowContents) -> bool) -> Option<RowContents> {
        let row = self.row.take()?;
        if is_it(&row) {
            return Some(row);
        }
        if !row.compared {
            take_back(&mut self.proved, Some(&row));
        }
        None
    }

    /// A run of `content` booked as `booked` says, at the end `proof` is of.
    fn book(&mut self, content: Option<&str>, booked: &BookedRun, proof: &RunProof) {
        let content = content.map(str::to_owned);
        let held = self.went_on_with(|row| {
            if booked.opened {
                // The first run on a row a head opened: the row this memory holds of no run yet.
                booked.after_head && row.first_run.is_none()
            } else {
                row.first_run == booked.first_run
            }
        });
        let mut row = match held {
            Some(row) => row,
            None if booked.opened && !booked.after_head => RowContents::begun(proof),
            None => RowContents::unseen(booked.first_run.as_deref()),
        };
        row.first_run.clone_from(&booked.first_run);
        row.last_run = Some(booked.run.clone());
        row.last_changed = booked.least.is_some();
        if booked.read_back {
            row.read_back.clone_from(&content);
        }
        note_least(&mut row.contents, content, booked.least);
        row.max_runs = row.max_runs.into_iter().chain(booked.max_runs).min();
        row.note_run(proof);
        self.row = Some(row);
    }

    /// A chain's head of `content` left the row `handed` says to the steps after it, at the end `proof` is
    /// of.
    fn hand_on(&mut self, content: Option<&str>, handed: &HandedOn, proof: &RunProof) {
        let held = self.went_on_with(|row| !handed.opened && row.first_run == handed.first_run);
        let mut row = match held {
            Some(row) => row,
            None if handed.opened => RowContents::begun(proof),
            None => RowContents::unseen(handed.first_run.as_deref()),
        };
        row.heads.insert(content.map(str::to_owned));
        row.note_run(proof);
        self.row = Some(row);
    }
}
