// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 (since 0.12.206; `runtime-client` revision 58; `contracts/ledger-observer.md`
//! §11.12): what the ledger says of the reclaiming of a run's records. A record whose look-back is over
//! may be taken out of the ledger, so a run that lacks a step, or what one of its steps recognized, is
//! one of two things: its records were reclaimed, which the ledger keeps a row of, or they were never
//! recorded, of which there is none.
//!
//! - **A run** has [`RunReclaimed`] exactly when the ledger has something to say of it; without it
//!   nothing of the run was reclaimed.
//! - **Who carries it.** The row of a `QueryRuns` page that asks for it
//!   (`QueryRunsRequest::with_reclaimed`), and `ReclaimedRuns`, which answers it of runs a reader
//!   already has, however it read them.
//! - **Not known.** A row of the ledger that does not read is no silence: the run has
//!   [`RunReclaimed::unread_code`], and the rest of the answer is as ever.

use super::query_runs::MAX_QUERY_RUNS_ROWS;
use crate::RunId;
use crate::outcome::CodeStr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most runs one `ReclaimedRuns` names: as many as a page of runs holds.
pub const MAX_RECLAIMED_RUNS: usize = MAX_QUERY_RUNS_ROWS as usize;

/// A class of a run's records that is reclaimed by itself (`RetentionClass`): how the run went, step
/// by step (`steps`), or the single frames that were read and the samples taken meanwhile
/// (`observations`). What was asked for and how it ended is never reclaimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReclaimedClass {
    Steps,
    Observations,
}

/// How far the reclaiming of one class of a run's records is. A class is reclaimed in rounds, for its
/// records do not all expire at once, and this is its latest round's. In each state some of the class
/// were taken out or are about to be, and a reader takes what is missing of it for reclaimed once
/// [`ReclaimedRecords::records`] says that some were.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReclaimState {
    /// Chosen, and being taken out: perhaps none is gone yet.
    Marked,
    /// The round is over: what was due is taken out. Records of the class that are not due yet, or are
    /// kept on purpose, may be left.
    Done,
    /// Stopped after a part was taken out: what is left is still there, and may be taken out later.
    Partial,
}

/// One class of a run's records as the ledger keeps its reclaiming: how far it is (`state`), how many
/// of its records were taken out up to now, in all its rounds and whatever its state (`records`: 0
/// while it is first `marked` and none is gone yet), and when that was last written (`at_unix_ms`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReclaimedRecords {
    pub class: ReclaimedClass,
    pub state: ReclaimState,
    pub records: u64,
    pub at_unix_ms: u64,
}

/// What the ledger says of the reclaiming of one run's records: each class it has a row of, `steps`
/// first; and, where a row did not read, the code of why (`unread_code`): whether a class that is not
/// in `classes` was reclaimed is then not known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunReclaimed {
    pub classes: Vec<ReclaimedRecords>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread_code: Option<CodeStr>,
}

impl RunReclaimed {
    /// Nothing is known of the run's reclaiming, because of `code`.
    pub fn unread(code: CodeStr) -> Self {
        Self {
            classes: Vec::new(),
            unread_code: Some(code),
        }
    }

    /// Whether it says something, and of each class once, in their order.
    pub fn is_well_formed(&self) -> bool {
        (!self.classes.is_empty() || self.unread_code.is_some())
            && self
                .classes
                .windows(2)
                .all(|pair| pair[0].class < pair[1].class)
    }
}

/// One run of a [`ReclaimedRunsView`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReclaimedRun {
    pub run_id: RunId,
    pub reclaimed: RunReclaimed,
}

/// What `ReclaimedRuns` answers (`RuntimeResult::ReclaimedRunsRead`): of the runs it named, in their
/// order, those the ledger says something of. Of a run that is not in it nothing was reclaimed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReclaimedRunsView {
    pub runs: Vec<ReclaimedRun>,
}

impl ReclaimedRunsView {
    /// Whether it answers a request that named `asked`: each run one of them, once, with something
    /// said of it.
    pub fn answers(&self, asked: &[RunId]) -> bool {
        let mut seen = BTreeSet::new();
        self.runs.iter().all(|run| {
            asked.contains(&run.run_id) && seen.insert(run.run_id) && run.reclaimed.is_well_formed()
        })
    }
}

/// Whether `runs` are what a `ReclaimedRuns` may name: 1 to [`MAX_RECLAIMED_RUNS`], each once.
pub(super) fn reclaimed_runs_valid(runs: &[RunId]) -> bool {
    !runs.is_empty()
        && runs.len() <= MAX_RECLAIMED_RUNS
        && runs.iter().collect::<BTreeSet<_>>().len() == runs.len()
}

// The wire shapes: a request without the new member and an answer that has nothing to say keep their
// bytes; the request and the view of the kind go there and back.
#[cfg(test)]
#[path = "reclaimed_runs/gate_285_r9a.rs"]
mod gate_285_r9a;
